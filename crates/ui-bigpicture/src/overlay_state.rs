//! Cross-satellite overlay coordination state (`PendingBpDest`, in-game return
//! and Compose OSK flags, `running_game`, `mark_moment`, `next_output`).

use gpui_kit::{App, Global};
use irori_core::GameId;

/// Destination tab/view when promoting from the in-game overlay drawer to full
/// Big Picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingBpDest {
    QuickAccess,
    Home,
    Library,
    Mods,
}

#[derive(Default)]
struct SharedOverlayFlags {
    pending_ingame_return: bool,
    #[cfg(windows)]
    drawer_return: Option<(GameId, std::time::Instant)>,
    pending_compose_osk: bool,
    pending_bp_dest: Option<PendingBpDest>,
}

impl Global for SharedOverlayFlags {}

fn flags(cx: &mut App) -> &mut SharedOverlayFlags {
    cx.default_global::<SharedOverlayFlags>()
}

pub fn set_pending_ingame_return(value: bool, cx: &mut App) {
    let state = flags(cx);
    state.pending_ingame_return = value;
    #[cfg(windows)]
    {
        state.drawer_return = None;
    }
}

/// Keep the verified launch through the next Big Picture visit. A newer
/// game may also be playing by the time the shell renders.
#[cfg(windows)]
pub fn set_drawer_return(target: &irori_services::game_window::DrawerTarget, cx: &mut App) {
    let state = flags(cx);
    state.pending_ingame_return = true;
    state.drawer_return = Some((target.game().clone(), target.session()));
}

#[cfg(windows)]
pub fn take_drawer_return(cx: &mut App) -> Option<(GameId, std::time::Instant)> {
    flags(cx).drawer_return.take()
}

pub fn take_pending_ingame_return(cx: &mut App) -> bool {
    cx.has_global::<SharedOverlayFlags>()
        && std::mem::take(&mut cx.global_mut::<SharedOverlayFlags>().pending_ingame_return)
}

pub fn request_compose_osk(cx: &mut App) {
    flags(cx).pending_compose_osk = true;
}

pub fn take_pending_compose_osk(cx: &mut App) -> bool {
    cx.has_global::<SharedOverlayFlags>()
        && std::mem::take(&mut cx.global_mut::<SharedOverlayFlags>().pending_compose_osk)
}

pub fn set_pending_bp_dest(dest: Option<PendingBpDest>, cx: &mut App) {
    flags(cx).pending_bp_dest = dest;
}

pub fn take_pending_bp_dest(cx: &mut App) -> Option<PendingBpDest> {
    cx.has_global::<SharedOverlayFlags>()
        .then(|| cx.global_mut::<SharedOverlayFlags>().pending_bp_dest.take())
        .flatten()
}

pub fn overlay_prefs(cx: &App) -> irori_core::settings::OverlayPrefs {
    cx.try_global::<irori_ui::Models>()
        .map(|m| m.settings.read(cx).app.overlay.clone())
        .unwrap_or_default()
}

/// Confirm against the exact launch selected in the picker and let all
/// post-game operations finish before switching or restarting.
pub async fn stop_and_wait(
    b: &irori_services::Backend,
    id: &GameId,
    generation: u64,
) -> anyhow::Result<()> {
    let mut rx = b.activity.subscribe();
    b.stop_session(id, generation).await?;
    let changed = tokio::time::timeout(
        std::time::Duration::from_secs(180),
        rx.wait_for(|s| s.get(id).is_none_or(|e| e.generation != generation)),
    )
    .await??;
    anyhow::ensure!(changed.get(id).is_none(), "game session changed");
    Ok(())
}

/// Do not dispatch controller actions to an arbitrary game.
pub fn running_game(cx: &App) -> Option<GameId> {
    cx.try_global::<irori_ui::Models>()?;
    irori_ui::activity::target(cx)
}

/// Mark this moment of `game` (capture screenshot + journal note) and emit a notice.
pub fn mark_moment(game: GameId, cx: &App) {
    use irori_core::{Notice, NoticeLevel};
    let backend = irori_ui::backend(cx);
    let b = backend.clone();
    backend.spawn(async move {
        let marked = b.mark_moment(&game).await;
        let title = marked.title.as_str();
        let notice = match &marked.capture {
            Ok(_) => Notice::new(NoticeLevel::Success, format!("Moment of {title} marked")).keys(
                "bigpicture.overlay.moment_marked",
                Some("bigpicture.overlay.moment_marked_message"),
                &[("title", title)],
            ),
            Err(e) => Notice::new(
                NoticeLevel::Warning,
                format!("Moment of {title} marked without a screenshot"),
            )
            .message(e.clone())
            .keys(
                "bigpicture.overlay.moment_no_screenshot",
                None,
                &[("title", title)],
            ),
        };
        b.bus.notice(notice.game(game));
    });
}

/// The sound output `step` places from the current one, wrapping around;
/// `None` with fewer than two.
pub fn next_output(
    outputs: &[irori_services::audio::AudioOutput],
    step: i32,
) -> Option<&irori_services::audio::AudioOutput> {
    if outputs.len() < 2 {
        return None;
    }
    let len = outputs.len() as i32;
    let now = outputs.iter().position(|o| o.current).unwrap_or(0) as i32;
    outputs.get((now + step).rem_euclid(len) as usize)
}

/// Queue an `AppSettings` mutation off the UI thread.
pub fn update_app_settings(
    mutate: impl FnOnce(&mut irori_core::AppSettings) + Send + 'static,
    cx: &App,
) {
    let b = irori_ui::backend(cx);
    irori_ui::state::enqueue(cx, async move {
        b.settings.update_app(mutate);
    });
}

/// `(total_active, store_paused, all_paused)` across store and web queues.
pub fn downloads_pause_state(cx: &App) -> (usize, bool, bool) {
    let dl = irori_ui::models(cx).downloads.read(cx);
    let (queue, web) = (&dl.queue, &dl.web);
    let total = queue.active.len() + web.active.len();
    let store_paused = queue.paused
        || queue
            .current()
            .is_some_and(|c| c.state == irori_services::DownloadState::Paused);
    let web_paused = web.paused
        || (!web.active.is_empty()
            && web
                .active
                .iter()
                .all(|w| w.state == irori_services::WebDownloadState::Paused));
    let all_paused = total > 0
        && (queue.active.is_empty() || store_paused)
        && (web.active.is_empty() || web_paused);
    (total, store_paused, all_paused)
}

/// Short summary string of active store/web/local downloads for Big Picture
/// chrome and Quick Access.
pub fn downloads_summary(cx: &App) -> Option<gpui_kit::SharedString> {
    use gpui_kit::SharedString;
    use irori_ui::i18n::t_args;

    let (dl_active, store_paused, all_paused) = downloads_pause_state(cx);
    let m = irori_ui::models(cx);
    let dl = m.downloads.read(cx);
    let local_active = dl.local_tasks.active.len();
    let total_active = dl_active + local_active;
    if total_active == 0 {
        return None;
    }
    if all_paused && local_active == 0 {
        return Some(t_args(
            "bigpicture.downloads.paused",
            &[("count", total_active.to_string().as_str())],
        ));
    }
    let (queue, web) = (&dl.queue, &dl.web);
    let store_current = queue.current();
    let web_running = (!web.paused)
        .then(|| {
            web.active.iter().find(|w| w.state.is_busy()).or_else(|| {
                web.active
                    .iter()
                    .find(|w| w.state != irori_services::WebDownloadState::Paused)
            })
        })
        .flatten();
    let local_current = dl.local_tasks.current();
    let waiting = total_active.saturating_sub(1);
    let (title, pct) = if let Some(cur) = store_current.filter(|_| !store_paused) {
        let pct = m
            .statuses
            .read(cx)
            .get(&cur.id)
            .and_then(|s| s.progress)
            .and_then(|p| p.percent)
            .map(|p| format!("{p:.0}"));
        (cur.title.clone(), pct)
    } else if let Some(w) = web_running {
        (
            w.title.clone(),
            w.progress_percent().map(|p| format!("{p:.0}")),
        )
    } else if let Some(lt) = local_current {
        (lt.title.clone(), lt.percent.map(|p| p.to_string()))
    } else {
        let title = store_current
            .map(|c| c.title.clone())
            .or_else(|| web.active.first().map(|w| w.title.clone()))?;
        (title, None)
    };
    let count = waiting.to_string();
    let (k_q, k_pq) = if waiting == 1 {
        (
            "bigpicture.downloads.queued_one",
            "bigpicture.downloads.progress_queued_one",
        )
    } else {
        (
            "bigpicture.downloads.queued_other",
            "bigpicture.downloads.progress_queued_other",
        )
    };
    Some(match (pct, waiting) {
        (None, 0) => SharedString::from(title),
        (Some(p), 0) => t_args(
            "bigpicture.downloads.progress",
            &[("title", title.as_str()), ("percent", p.as_str())],
        ),
        (None, _) => t_args(k_q, &[("title", title.as_str()), ("count", count.as_str())]),
        (Some(p), _) => t_args(
            k_pq,
            &[
                ("title", title.as_str()),
                ("percent", p.as_str()),
                ("count", count.as_str()),
            ],
        ),
    })
}

/// Derive action availability from the live session rather than granting
/// stop/restart to every Playing badge (tools and observations included).
pub fn game_state(game: &irori_core::GameInfo, cx: &App) -> crate::model::GameState {
    use crate::model::{GameState, is_romm_game};
    use irori_ui::models;
    let m = models(cx);
    let id = game.id();
    let lib = m.library.read(cx);
    let statuses = m.statuses.read(cx);
    let activity = irori_ui::backend(cx).activity.snapshot();
    let entry = activity.get(&id);
    GameState {
        installed: game.is_installed,
        installable: game.installable,
        playing: entry.map_or_else(|| statuses.is_playing(&id), |e| e.controls()),
        busy: statuses.kind(&id).filter(|k| k.is_busy()),
        in_queue: m.downloads.read(cx).queue.active.iter().any(|i| i.id == id),
        has_update: lib.has_update(&id),
        favourite: lib.is_favourite(&id),
        hidden: lib.is_hidden(&id),
        external: !irori_ui::backend(cx).store_manages_installs(&id.runner),
        read_only: id.runner.is_read_only()
            || entry
                .is_some_and(|e| !e.controls() && e.phase != irori_core::activity::Phase::Starting),
        needs_prepare: false,
        sync_romm: is_romm_game(&id) && irori_ui::hooks::romm_configured(cx),
    }
}

/// Show a live clock only for a controllable session.
pub fn activity_label(
    id: &GameId,
    state: crate::model::GameState,
    cx: &App,
) -> Option<gpui_kit::SharedString> {
    use irori_ui::i18n::t;
    if !state.playing {
        return state
            .read_only
            .then(|| irori_ui::activity::passive_key(id, cx))
            .flatten()
            .map(t);
    }
    let base = t("bigpicture.badge.playing");
    Some(match irori_ui::backend(cx).playing_for(id) {
        Some(dur) if dur.as_secs() >= 60 => {
            format!("{base} · {}", crate::text::playtime(dur.as_secs() / 60)).into()
        }
        _ => base,
    })
}

/// Flush queued profile edits before stopping the exact confirmed launch.
pub fn finish_session(
    id: irori_core::GameId,
    started: std::time::Instant,
    restart: bool,
    cx: &App,
) -> irori_ui::BackendTask<anyhow::Result<()>> {
    let backend = irori_ui::backend(cx);
    let (tx, rx) = tokio::sync::oneshot::channel();
    irori_ui::state::enqueue(cx, async move {
        if tx.send(()).is_err() {
            tracing::debug!("session action cancelled");
        }
    });
    irori_ui::run(cx, async move {
        rx.await?;
        backend.finish_confirmed_game(&id, started, restart).await
    })
}

/// Keep the last local launch across visibility changes without retaining the
/// catalog or redirecting navigation for a recovered or externally observed game.
pub struct HomeReturn {
    known: Vec<(GameId, Option<u64>)>,
    pending: Option<GameId>,
}

impl HomeReturn {
    pub fn new(cx: &App) -> Self {
        Self {
            known: Self::launched(cx),
            pending: None,
        }
    }

    /// Remember the newest launch, even if it also ends before the next draw.
    pub fn sync(&mut self, hidden: bool, showing_log: bool, cx: &App) -> Option<GameId> {
        let active = Self::launched(cx);
        if showing_log {
            self.pending = None;
        } else if let Some((id, _)) = active.iter().find(|e| !self.known.contains(e)) {
            self.pending = Some(id.clone());
        }
        self.known = active;
        if hidden { None } else { self.pending.take() }
    }

    fn launched(cx: &App) -> Vec<(GameId, Option<u64>)> {
        let b = irori_ui::backend(cx);
        let live = b.activity.snapshot();
        let mut games: Vec<_> = live
            .entries()
            .iter()
            .filter(|e| {
                e.origin == irori_core::activity::Origin::Launch
                    && e.playing()
                    && !b.concealed(&e.game)
            })
            .map(|e| (e.game.clone(), Some(e.generation)))
            .collect();
        games.extend(
            irori_ui::models(cx)
                .statuses
                .read(cx)
                .playing()
                .filter(|id| live.get(id).is_none() && !b.concealed(id))
                .map(|id| (id.clone(), None)),
        );
        games
    }
}
