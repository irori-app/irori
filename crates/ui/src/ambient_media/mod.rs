//! Single global controller arbitrating Big Picture video previews, per-game
//! theme music, per-collection music, library background music, and inline
//! editor auditions.
//!
//! Priority order (highest to lowest):
//! 1. Running/launching game, startup intro, inactive window, disallowed
//!    Desktop route, or `suspend_all`.
//! 2. `TrailerPlayer` on a game page.
//! 3. Editor audition (`Play` / `Stop` inside `EditGameDialog` or collection editors).
//! 4. External media player (`models(cx).now_playing` with `playing == true`)
//!    silences ambient audio while allowing muted Big Picture video to continue.
//! 5. Active Big Picture game preview with audio (or game-page / preview theme music).
//! 6. Collection music (`CategoryLook::music`), after a 450 ms settle delay.
//! 7. Library background music (`AmbientMediaPrefs::global_music`).

mod bgm;
mod preview;
mod queue;

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui_kit::{App, AppContext as _, Context, Entity, Global, SharedString, Subscription, Task};
use irori_core::{GameId, StatusKind};
use irori_services::CategoryRef;
use irori_services::media::{LocalMediaRequest, LocalMediaStop, MusicEvent, MusicStream};

use crate::models::models;
use crate::state::{backend, run, run_infallible};

use bgm::ActiveBgm;
use preview::ActivePreview;
pub use preview::PreviewTarget;
pub(crate) use preview::play_local_trailer;
pub use queue::display_name;
use queue::{FolderQueue, SavedPos};

const BGM_SETTLE_MS: u64 = 450;
const FADE_IN_MS: u32 = 600;
/// Settle time before downloading the focused game's HLS init + lead chunk in
/// Rust (no ffmpeg process yet, so fast scrolling spawns zero subprocesses).
const REMOTE_WARM_SETTLE_MS: u64 = 200;
/// How far ahead of `reveal_at` to spawn `ffmpeg` so frame 1 is decoded right
/// when the configured dwell finishes (progressive proxy streams lead chunk).
const FFMPEG_PREWARM_LEAD_MS: u64 = 180;
const STORE_TRAILER_SKIP: Duration = Duration::from_secs(6);
const IDLE_PREVIEW_STOP: Duration = Duration::from_secs(180);
const LAUNCH_HOLD_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_SAVED_POSITIONS: usize = 64;
const MAX_FOLDER_QUEUES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Desktop,
    BigPicture,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MusicSourceKind {
    Theme(GameId),
    Collection,
    Global,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicPillInfo {
    pub label: SharedString,
    pub muted: bool,
    pub can_skip: bool,
    pub kind: MusicSourceKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LaunchHold {
    pub(super) id: GameId,
    pub(super) seen_busy: bool,
}

/// Whether a launch hold can be released given the game's latest registry
/// status. Ignores stale `Done`/`None` statuses left from an earlier run until
/// the game actually enters `Launching`/`Playing` (or fails immediately).
pub(super) fn launch_over(hold: &mut LaunchHold, status: Option<StatusKind>) -> bool {
    match status {
        Some(StatusKind::Launching | StatusKind::Playing) => {
            hold.seen_busy = true;
            false
        }
        Some(StatusKind::Error) => true,
        _ => hold.seen_busy,
    }
}

enum AuditionHandle {
    Pcm(MusicStream),
    Local(LocalMediaStop),
}

impl Drop for AuditionHandle {
    fn drop(&mut self) {
        match self {
            Self::Pcm(_s) => {}
            Self::Local(_s) => {}
        }
    }
}

struct GlobalController(Entity<AmbientMediaController>);
impl Global for GlobalController {}

/// Get or lazily create the single global [`AmbientMediaController`].
pub fn controller(cx: &mut App) -> Entity<AmbientMediaController> {
    if let Some(g) = cx.try_global::<GlobalController>() {
        return g.0.clone();
    }
    let entity = cx.new(AmbientMediaController::new);
    cx.set_global(GlobalController(entity.clone()));
    entity
}

pub fn try_controller(cx: &App) -> Option<Entity<AmbientMediaController>> {
    cx.try_global::<GlobalController>().map(|g| g.0.clone())
}

pub fn set_intro_active(active: bool, cx: &mut App) {
    if let Some(c) = try_controller(cx) {
        c.update(cx, |this, cx| this.set_intro_active(active, cx));
    }
}

/// Immediately silence ambient audio when launching `id`, before the game
/// appears in `running_games`. Automatically expires after 60 s if the game
/// never enters a busy state.
pub fn hold_for_launch(id: GameId, cx: &mut App) {
    if let Some(c) = try_controller(cx) {
        c.update(cx, |this, cx| this.hold_for_launch(id, cx));
    }
}

pub fn pause_for_trailer(cx: &mut App) {
    if let Some(c) = try_controller(cx) {
        c.update(cx, |this, cx| {
            if !this.trailer_playing {
                this.trailer_playing = true;
                this.reconcile(cx);
            }
        });
    }
}

pub fn resume_after_trailer(cx: &mut App) {
    if let Some(c) = try_controller(cx) {
        c.update(cx, |this, cx| {
            if this.trailer_playing {
                this.trailer_playing = false;
                this.reconcile(cx);
            }
        });
    }
}

pub fn stop_audition(cx: &mut App) {
    if let Some(c) = try_controller(cx) {
        c.update(cx, |this, cx| this.stop_audition(cx));
    }
}

pub fn toggle_mute(cx: &mut App) {
    if let Some(c) = try_controller(cx) {
        c.update(cx, |this, cx| this.toggle_mute(cx));
    }
}

pub fn next_track(cx: &mut App) {
    if let Some(c) = try_controller(cx) {
        c.update(cx, |this, cx| this.next_track(cx));
    }
}

pub fn prev_track(cx: &mut App) {
    if let Some(c) = try_controller(cx) {
        c.update(cx, |this, cx| this.prev_track(cx));
    }
}

pub fn prefers_external(cx: &App) -> bool {
    try_controller(cx).is_some_and(|c| c.read(cx).prefer_external_when_paused)
}

pub fn set_prefers_external(prefer: bool, cx: &mut App) {
    if let Some(c) = try_controller(cx) {
        c.update(cx, |this, cx| {
            if this.prefer_external_when_paused != prefer {
                this.prefer_external_when_paused = prefer;
                cx.notify();
            }
        });
    }
}

pub fn step_music_volume(delta: i32, cx: &mut App) -> u32 {
    let cur = models(cx).settings.read(cx).app.ambient_media.music_volume as i32;
    let next = (cur + delta).clamp(0, 100) as u32;
    if let Some(c) = try_controller(cx) {
        c.read(cx).set_live_music_volume(next as f32 / 100.0);
    }
    let b = backend(cx);
    run_infallible(cx, async move {
        b.settings
            .update_app(move |s| s.ambient_media.music_volume = next);
    })
    .detach();
    next
}

/// Resolve `(video_path, audio_path)` for `id`, preferring manual overrides
/// over ScreenScraper-downloaded videos.
pub fn resolve_preview_media(id: &GameId, cx: &App) -> (Option<PathBuf>, Option<PathBuf>) {
    let (manual_v, manual_a) = {
        let lib = models(cx).library.read(cx);
        let (v, a) = lib.preview_media(id);
        (v.map(PathBuf::from), a.map(PathBuf::from))
    };
    let video = manual_v.or_else(|| backend(cx).screenscraper_video_for(id));
    (video, manual_a)
}

pub fn note_activity(cx: &mut App) {
    if let Some(c) = try_controller(cx) {
        c.update(cx, |this, cx| this.note_preview_activity(cx));
    }
}

pub fn suspend_all(cx: &mut App) {
    if let Some(c) = try_controller(cx) {
        c.update(cx, |this, cx| {
            this.disarm_game_preview(cx);
            this.stop_bgm(true);
            this.stop_audition(cx);
            cx.notify();
        });
    }
}

pub struct AmbientMediaController {
    pub(super) active_surface: Option<Surface>,
    pub(super) window_active: bool,
    pub(super) route_allows_desktop: bool,
    pub(super) intro_active: bool,
    pub(super) launch_hold: Option<LaunchHold>,
    launch_hold_timer: Option<Task<()>>,
    pub(super) game_running: bool,
    external_playing: bool,
    pub(super) trailer_playing: bool,
    pub(super) session_muted: bool,
    prefer_external_when_paused: bool,
    audition_handle: Option<AuditionHandle>,
    audition_label: Option<SharedString>,
    audition_gen: u64,
    pub(super) collection_target: Option<(CategoryRef, PathBuf, SharedString)>,
    pub(super) game_page_audio: Option<(GameId, PathBuf, SharedString)>,
    pub(super) preview_theme_audio: Option<(GameId, PathBuf, SharedString)>,
    /// True while dwelling between two games that both have theme music,
    /// preventing collection/library BGM from flickering on between themes.
    pub(super) theme_handoff_hold: bool,
    pub(in crate::ambient_media) bgm: Option<ActiveBgm>,
    pub(super) paused_pill: Option<MusicPillInfo>,
    pub(super) bgm_settle: Option<Task<()>>,
    pub(super) bgm_task: Option<Task<()>>,
    pub(super) bgm_pending_key: Option<String>,
    pub(super) last_active_source_key: Option<String>,
    pub(super) bgm_gen: u64,
    pub(super) bgm_failures: usize,
    pub(in crate::ambient_media) saved_positions: HashMap<String, SavedPos>,
    pub(in crate::ambient_media) folder_queues: HashMap<PathBuf, FolderQueue>,
    pub(super) preview_target: Option<PreviewTarget>,
    pub(super) preview_window: Option<gpui_kit::AnyWindowHandle>,
    pub(super) focused_game_since: Option<(GameId, Instant)>,
    pub(super) preview_dwell: Option<Task<()>>,
    pub(super) preview_idle_timer: Option<Task<()>>,
    pub(in crate::ambient_media) preview: Option<ActivePreview>,
    pub(super) preview_gen: u64,
    _subs: Vec<Subscription>,
}

impl AmbientMediaController {
    fn new(cx: &mut Context<Self>) -> Self {
        let m = models(cx).clone();
        let game_running = m
            .statuses
            .read(cx)
            .all()
            .any(|s| matches!(s.kind, StatusKind::Playing | StatusKind::Launching));
        let external_playing = m
            .now_playing
            .read(cx)
            .state
            .players
            .iter()
            .any(|p| p.playing);
        let subs = vec![
            cx.observe(&m.statuses, |this, statuses, cx| {
                let busy = statuses
                    .read(cx)
                    .all()
                    .any(|s| matches!(s.kind, StatusKind::Playing | StatusKind::Launching));
                if this.game_running != busy || this.launch_hold.is_some() {
                    this.game_running = busy;
                    this.reconcile(cx);
                }
            }),
            cx.observe(&m.now_playing, |this, np, cx| {
                let ext = np.read(cx).state.players.iter().any(|p| p.playing);
                if ext {
                    this.prefer_external_when_paused = false;
                }
                if this.external_playing != ext {
                    this.external_playing = ext;
                    this.reconcile(cx);
                }
            }),
            cx.observe(&m.settings, |this, _, cx| {
                this.reconcile(cx);
            }),
        ];
        cx.on_release(|this, cx| {
            this.drop_preview_images(cx);
            this.preview = None;
            this.bgm = None;
            this.audition_handle = None;
        })
        .detach();
        Self {
            active_surface: None,
            window_active: true,
            route_allows_desktop: true,
            intro_active: false,
            launch_hold: None,
            launch_hold_timer: None,
            game_running,
            external_playing,
            trailer_playing: false,
            session_muted: false,
            prefer_external_when_paused: false,
            audition_handle: None,
            audition_label: None,
            audition_gen: 0,
            collection_target: None,
            game_page_audio: None,
            preview_theme_audio: None,
            theme_handoff_hold: false,
            bgm: None,
            paused_pill: None,
            bgm_settle: None,
            bgm_task: None,
            bgm_pending_key: None,
            bgm_gen: 0,
            bgm_failures: 0,
            last_active_source_key: None,
            saved_positions: HashMap::new(),
            folder_queues: HashMap::new(),
            preview_target: None,
            preview_window: None,
            focused_game_since: None,
            preview_dwell: None,
            preview_idle_timer: None,
            preview: None,
            preview_gen: 0,
            _subs: subs,
        }
    }

    pub(super) fn is_blocked_by_scene(&self) -> bool {
        self.game_running
            || self.launch_hold.is_some()
            || !self.window_active
            || self.trailer_playing
            || self.intro_active
    }

    pub(super) fn audio_suppressed_ignoring_mute(&self) -> bool {
        self.external_playing || self.trailer_playing || self.is_auditioning()
    }

    pub(super) fn audio_suppressed(&self) -> bool {
        self.session_muted || self.audio_suppressed_ignoring_mute()
    }

    pub fn set_intro_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.intro_active != active {
            self.intro_active = active;
            self.reconcile(cx);
        }
    }

    pub fn hold_for_launch(&mut self, id: GameId, cx: &mut Context<Self>) {
        self.launch_hold = Some(LaunchHold {
            id: id.clone(),
            seen_busy: false,
        });
        self.launch_hold_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LAUNCH_HOLD_TIMEOUT).await;
            this.update(cx, |this, cx| {
                if this
                    .launch_hold
                    .as_ref()
                    .is_some_and(|h| h.id == id && !h.seen_busy)
                {
                    this.launch_hold = None;
                    this.reconcile(cx);
                }
            })
            .ok();
        }));
        self.reconcile(cx);
    }

    pub fn set_surface(&mut self, surface: Surface, cx: &mut Context<Self>) {
        if self.active_surface == Some(surface) {
            return;
        }
        self.active_surface = Some(surface);
        if surface != Surface::BigPicture {
            self.disarm_game_preview(cx);
        }
        self.reconcile(cx);
    }

    pub fn set_window_active(&mut self, surface: Surface, active: bool, cx: &mut Context<Self>) {
        if self.active_surface != Some(surface) || self.window_active == active {
            return;
        }
        self.window_active = active;
        self.reconcile(cx);
    }

    pub fn set_desktop_route_allowed(&mut self, allowed: bool, cx: &mut Context<Self>) {
        if self.route_allows_desktop != allowed {
            self.route_allows_desktop = allowed;
            if self.active_surface == Some(Surface::Desktop) {
                self.reconcile(cx);
            }
        }
    }

    pub fn set_collection(
        &mut self,
        surface: Surface,
        collection: Option<(CategoryRef, PathBuf, SharedString)>,
        cx: &mut Context<Self>,
    ) {
        if (self.active_surface.is_some() && self.active_surface != Some(surface))
            || self.collection_target == collection
        {
            return;
        }
        self.collection_target = collection;
        self.reconcile(cx);
    }

    pub fn set_game_page_audio(
        &mut self,
        surface: Surface,
        audio: Option<(GameId, PathBuf, SharedString)>,
        cx: &mut Context<Self>,
    ) {
        if (self.active_surface.is_some() && self.active_surface != Some(surface))
            || self.game_page_audio == audio
        {
            return;
        }
        self.game_page_audio = audio;
        self.reconcile(cx);
    }

    pub fn start_audition(
        &mut self,
        req: LocalMediaRequest,
        label: SharedString,
        cx: &mut Context<Self>,
    ) {
        self.start_audition_with_main_track(req, label, None, cx);
    }

    pub fn start_audition_with_main_track(
        &mut self,
        req: LocalMediaRequest,
        label: SharedString,
        main_track: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.stop_audition(cx);
        self.disarm_game_preview(cx);
        self.stop_bgm(true);
        if cfg!(test) {
            return;
        }
        self.audition_gen += 1;
        let generation = self.audition_gen;
        let b = backend(cx);
        self.audition_label = Some(label);
        if req.video_path.is_none()
            && let Some(path) = req.audio_path.clone()
        {
            let vol = req.volume.unwrap_or(0.5);
            let start = req.start;
            let loop_single = req.loop_single;
            let resolve = run_infallible(cx, async move {
                let probe = b.probe_local_media(path.clone()).await;
                let track = if probe.is_dir {
                    let mut queue = FolderQueue::new(b.list_audio_folder(path).await);
                    match main_track {
                        Some(name) => queue.start_with_main_track(&name),
                        None => queue.next_track(),
                    }
                } else if probe.exists {
                    Some(path)
                } else {
                    None
                };
                track.map(|t| b.play_music_pcm(t, start, loop_single, vol, false))
            });
            cx.spawn(async move |this, cx| {
                let Some(Some(mut stream)) = resolve.await else {
                    this.update(cx, |this, cx| {
                        if this.audition_gen == generation {
                            this.audition_label = None;
                            this.reconcile(cx);
                        }
                    })
                    .ok();
                    return;
                };
                let (_dummy_tx, dummy_rx) = tokio::sync::mpsc::channel(1);
                let mut ev_rx = std::mem::replace(&mut stream.events, dummy_rx);
                let ok = this
                    .update(cx, |this, cx| {
                        if this.audition_gen == generation {
                            this.audition_handle = Some(AuditionHandle::Pcm(stream));
                            cx.notify();
                            return true;
                        }
                        false
                    })
                    .unwrap_or(false);
                if !ok {
                    return;
                }
                while let Some(ev) = ev_rx.recv().await {
                    if matches!(ev, MusicEvent::Ended | MusicEvent::Failed(_)) {
                        this.update(cx, |this, cx| {
                            if this.audition_gen == generation {
                                this.audition_handle = None;
                                this.audition_label = None;
                                this.reconcile(cx);
                            }
                        })
                        .ok();
                        break;
                    }
                }
            })
            .detach();
            cx.notify();
            return;
        }
        let task = run(cx, async move { b.play_local_media(req).await });
        cx.spawn(async move |this, cx| {
            let Ok(media) = task.await else {
                this.update(cx, |this, cx| {
                    if this.audition_gen == generation {
                        this.audition_label = None;
                        this.reconcile(cx);
                    }
                })
                .ok();
                return;
            };
            this.update(cx, |this, cx| {
                if this.audition_gen == generation {
                    this.audition_handle = Some(AuditionHandle::Local(media.stop));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub fn stop_audition(&mut self, cx: &mut Context<Self>) {
        self.audition_gen += 1;
        if self.audition_handle.take().is_some() || self.audition_label.take().is_some() {
            self.reconcile(cx);
        }
    }

    pub fn is_auditioning(&self) -> bool {
        self.audition_handle.is_some() || self.audition_label.is_some()
    }

    pub fn audition_label(&self) -> Option<&SharedString> {
        self.audition_label.as_ref()
    }

    pub fn is_muted(&self) -> bool {
        self.session_muted
    }

    pub fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        self.session_muted = !self.session_muted;
        if let Some(bgm) = &self.bgm
            && let Some(stream) = &bgm.stream
        {
            stream.set_paused(self.session_muted);
            self.sync_preview_audio(cx);
            cx.notify();
            return;
        }
        self.sync_preview_audio(cx);
        self.reconcile(cx);
    }

    /// Glide the active music stream's volume smoothly on all platforms without
    /// restarting `ffmpeg`.
    pub fn set_live_music_volume(&self, gain: f32) {
        if let Some(bgm) = &self.bgm
            && let Some(stream) = &bgm.stream
        {
            stream.set_volume(gain);
        }
    }

    pub fn now_playing_pill(&self) -> Option<MusicPillInfo> {
        if let Some(bgm) = self.bgm.as_ref() {
            return Some(MusicPillInfo {
                label: bgm.label.clone(),
                muted: self.session_muted,
                can_skip: bgm.is_folder && bgm.track_count >= 2,
                kind: bgm.kind.clone(),
            });
        }
        if self.session_muted && !self.is_blocked_by_scene() && !self.external_playing {
            return self.paused_pill.clone();
        }
        None
    }

    pub(super) fn reconcile(&mut self, cx: &mut Context<Self>) {
        let b = backend(cx);
        if let Some(hold) = &mut self.launch_hold {
            let status = b.statuses.get(&hold.id).map(|s| s.kind);
            if launch_over(hold, status) {
                self.launch_hold = None;
                self.launch_hold_timer = None;
            }
        }
        let blocked = self.is_blocked_by_scene() || !b.running_games().is_empty();
        if blocked {
            self.disarm_game_preview(cx);
            self.paused_pill = None;
            self.stop_bgm(true);
            cx.notify();
            return;
        }
        let prefs = Self::prefs(cx);
        let preview_disallowed = self.preview.as_ref().is_some_and(|p| {
            !prefs.game_previews
                || (p.is_remote && (!prefs.store_trailer_fallback || b.working_offline()))
        });
        if preview_disallowed {
            self.disarm_game_preview(cx);
        }
        self.sync_preview_audio(cx);
        let desired_unmuted = self.desired_bgm_ignoring_mute(&prefs);
        let clear_last_if_uninterrupted = |this: &mut Self| {
            if !this.is_blocked_by_scene()
                && !this.audio_suppressed_ignoring_mute()
                && this.preview.as_ref().is_none_or(|p| !p.has_audio)
            {
                this.last_active_source_key = None;
            }
        };
        if self.session_muted {
            if let Some((src, path, lbl)) = desired_unmuted {
                let key = src.key();
                if self.last_active_source_key.as_deref() != Some(key.as_str()) {
                    self.last_active_source_key = None;
                }
                if let Some(bgm) = &self.bgm
                    && bgm.source_key == key
                    && bgm.source_path == path
                {
                    if let Some(stream) = &bgm.stream {
                        stream.set_volume(prefs.music_gain());
                        stream.set_paused(true);
                    }
                    cx.notify();
                    return;
                }
                let kind = match &src {
                    queue::BgmSource::Theme(id) => MusicSourceKind::Theme(id.clone()),
                    queue::BgmSource::Collection(_) => MusicSourceKind::Collection,
                    queue::BgmSource::Global => MusicSourceKind::Global,
                };
                self.paused_pill = Some(MusicPillInfo {
                    label: lbl,
                    muted: true,
                    can_skip: self
                        .folder_queues
                        .get(&path)
                        .is_some_and(|q| q.tracks().len() >= 2),
                    kind,
                });
            } else {
                clear_last_if_uninterrupted(self);
                self.paused_pill = None;
            }
            self.stop_bgm(true);
            cx.notify();
            return;
        }

        let Some((source, path, label)) = desired_unmuted else {
            clear_last_if_uninterrupted(self);
            self.paused_pill = None;
            self.stop_bgm(true);
            cx.notify();
            return;
        };
        let key = source.key();
        let kind = match &source {
            queue::BgmSource::Theme(id) => MusicSourceKind::Theme(id.clone()),
            queue::BgmSource::Collection(_) => MusicSourceKind::Collection,
            queue::BgmSource::Global => MusicSourceKind::Global,
        };
        if let Some(bgm) = &self.bgm
            && bgm.source_key == key
            && bgm.source_path == path
        {
            self.last_active_source_key = Some(key);
            if let Some(stream) = &bgm.stream {
                stream.set_volume(prefs.music_gain());
                stream.set_paused(false);
            }
            return;
        }
        if self.bgm_pending_key.as_deref() == Some(key.as_str()) {
            return;
        }
        self.schedule_bgm(key, path, label, kind, cx);
    }
}

pub(crate) enum TrailerActiveStop {
    Remote(irori_services::media::TrailerStop),
    Local(LocalMediaStop),
}

impl Drop for TrailerActiveStop {
    fn drop(&mut self) {
        match self {
            Self::Remote(_s) => {}
            Self::Local(_s) => {}
        }
    }
}

#[cfg(test)]
mod tests;
