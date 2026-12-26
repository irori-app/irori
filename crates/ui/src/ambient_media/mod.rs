//! Global controller arbitrating Big Picture video previews, per-game theme
//! music, collection music, library BGM, pack ambient BGM, and auditions.
//! Priority (highest to lowest): scene block > trailer > audition > external
//! player > game preview/theme > collection > global > pack ambient.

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
pub use bgm::stop_bgm_immediate_global;
use preview::ActivePreview;
pub use preview::PreviewTarget;
pub(crate) use preview::play_local_trailer;
pub use queue::display_name;
use queue::{FolderQueue, SavedPos};

const BGM_SETTLE_MS: u64 = 450;
const FADE_IN_MS: u32 = 600;
const REMOTE_WARM_SETTLE_MS: u64 = 200;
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
    PackAmbient,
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
    Pcm { _s: MusicStream },
    Local { _s: LocalMediaStop },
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

fn update_ctrl(
    cx: &mut App,
    f: impl FnOnce(&mut AmbientMediaController, &mut Context<AmbientMediaController>),
) {
    if let Some(c) = try_controller(cx) {
        c.update(cx, f);
    }
}

pub fn set_intro_active(active: bool, cx: &mut App) {
    update_ctrl(cx, |this, cx| this.set_intro_active(active, cx));
}

/// Silence ambient audio immediately when launching `id` (60 s fallback timeout).
pub fn hold_for_launch(id: GameId, cx: &mut App) {
    update_ctrl(cx, |this, cx| this.hold_for_launch(id, cx));
}

pub fn pause_for_trailer(cx: &mut App) {
    update_ctrl(cx, |this, cx| {
        if !this.trailer_playing {
            this.trailer_playing = true;
            this.reconcile(cx);
        }
    });
}

pub fn resume_after_trailer(cx: &mut App) {
    update_ctrl(cx, |this, cx| {
        if this.trailer_playing {
            this.trailer_playing = false;
            this.reconcile(cx);
        }
    });
}

pub fn stop_audition(cx: &mut App) {
    update_ctrl(cx, AmbientMediaController::stop_audition);
}

pub fn toggle_mute(cx: &mut App) {
    update_ctrl(cx, AmbientMediaController::toggle_mute);
}

pub fn next_track(cx: &mut App) {
    update_ctrl(cx, AmbientMediaController::next_track);
}

pub fn prev_track(cx: &mut App) {
    update_ctrl(cx, AmbientMediaController::prev_track);
}

pub fn prefers_external(cx: &App) -> bool {
    try_controller(cx).is_some_and(|c| c.read(cx).prefer_external_when_paused)
}

pub fn set_prefers_external(prefer: bool, cx: &mut App) {
    update_ctrl(cx, |this, cx| {
        if this.prefer_external_when_paused != prefer {
            this.prefer_external_when_paused = prefer;
            cx.notify();
        }
    });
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

/// Resolve `(video_path, audio_path)` for `id`, preferring manual overrides.
pub fn resolve_preview_media(id: &GameId, cx: &App) -> (Option<PathBuf>, Option<PathBuf>) {
    let (v, a) = models(cx).library.read(cx).preview_media(id);
    let video = v
        .map(PathBuf::from)
        .or_else(|| backend(cx).screenscraper_video_for(id));
    (video, a.map(PathBuf::from))
}

pub fn note_activity(cx: &mut App) {
    update_ctrl(cx, AmbientMediaController::note_preview_activity);
}

pub fn suspend_all(cx: &mut App) {
    update_ctrl(cx, |this, cx| {
        this.disarm_game_preview(cx);
        this.stop_bgm(true);
        this.stop_audition(cx);
        cx.notify();
    });
}

pub fn stop_bgm_immediate(cx: &mut App) {
    if let Some(c) = try_controller(cx) {
        c.update(cx, |this, cx| {
            this.stop_bgm_immediate();
            cx.notify();
        });
    } else {
        stop_bgm_immediate_global();
    }
}

#[derive(Default)]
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
    pub(super) pack_ambient: Option<(String, PathBuf, SharedString)>,
    pub(super) pack_ambient_enabled: bool,
    pub(super) duck_factor: f32,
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
        let pack_ambient_enabled = m.settings.read(cx).app.big_picture.pack_ambient_enabled;
        bgm::register_media_tuning_stop_hook();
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
            window_active: true,
            route_allows_desktop: true,
            game_running,
            external_playing,
            pack_ambient_enabled,
            duck_factor: 1.0,
            _subs: subs,
            ..Default::default()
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
                    let files = b.list_audio_folder(path).await;
                    main_track
                        .as_deref()
                        .and_then(|want| {
                            files
                                .iter()
                                .find(|p| p.file_name().and_then(|n| n.to_str()) == Some(want))
                                .cloned()
                        })
                        .or_else(|| files.into_iter().next())
                } else if probe.exists {
                    Some(path)
                } else {
                    None
                };
                track.map(|t| b.play_music_pcm(t, start, loop_single, vol, false))
            });
            cx.spawn(async move |this, cx| {
                let Some(Some(mut stream)) = resolve.await else {
                    this.update(cx, |this, cx| this.finish_audition(generation, cx))
                        .ok();
                    return;
                };
                let (_dummy_tx, dummy_rx) = tokio::sync::mpsc::channel(1);
                let mut ev_rx = std::mem::replace(&mut stream.events, dummy_rx);
                let ok = this
                    .update(cx, |this, cx| {
                        if this.audition_gen == generation {
                            this.audition_handle = Some(AuditionHandle::Pcm { _s: stream });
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
                        this.update(cx, |this, cx| this.finish_audition(generation, cx))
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
                this.update(cx, |this, cx| this.finish_audition(generation, cx))
                    .ok();
                return;
            };
            this.update(cx, |this, cx| {
                if this.audition_gen == generation {
                    this.audition_handle = Some(AuditionHandle::Local { _s: media.stop });
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn finish_audition(&mut self, generation: u64, cx: &mut Context<Self>) {
        if self.audition_gen == generation {
            self.audition_handle = None;
            self.audition_label = None;
            self.reconcile(cx);
        }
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

    pub fn set_pack_ambient(
        &mut self,
        track: Option<(String, PathBuf, SharedString)>,
        cx: &mut Context<Self>,
    ) {
        if self.pack_ambient != track {
            self.pack_ambient = track;
            self.reconcile(cx);
        }
    }

    pub fn set_duck_factor(&mut self, factor: f32, cx: &mut Context<Self>) {
        let clamped = if factor.is_finite() {
            factor.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if (self.duck_factor - clamped).abs() > f32::EPSILON {
            self.duck_factor = clamped;
            self.set_live_music_volume(Self::prefs(cx).music_gain());
        }
    }

    pub fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        self.session_muted = !self.session_muted;
        if let Some(bgm) = &self.bgm
            && bgm.set_control(None, Some(self.session_muted))
        {
            self.sync_preview_audio(cx);
            cx.notify();
            return;
        }
        self.sync_preview_audio(cx);
        self.reconcile(cx);
    }

    /// Glide the active music stream's volume smoothly without restarting `ffmpeg`.
    pub fn set_live_music_volume(&self, gain: f32) {
        if let Some(bgm) = &self.bgm {
            bgm.set_control(Some((gain * self.duck_factor).clamp(0.0, 1.0)), None);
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
        self.pack_ambient_enabled = models(cx)
            .settings
            .read(cx)
            .app
            .big_picture
            .pack_ambient_enabled;
        let preview_disallowed = self.preview.as_ref().is_some_and(|p| {
            !prefs.game_previews
                || (p.is_remote && (!prefs.store_trailer_fallback || b.working_offline()))
        });
        if preview_disallowed {
            self.disarm_game_preview(cx);
        }
        self.sync_preview_audio(cx);
        let gain = self.effective_music_gain(&prefs);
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
                    bgm.set_control(Some(gain), Some(true));
                    cx.notify();
                    return;
                }
                self.paused_pill = Some(MusicPillInfo {
                    label: lbl,
                    muted: true,
                    can_skip: self
                        .folder_queues
                        .get(&path)
                        .is_some_and(|q| q.tracks.len() >= 2),
                    kind: src.kind(),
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
        let kind = source.kind();
        let is_theme = matches!(kind, MusicSourceKind::Theme(_));
        if let Some(bgm) = &self.bgm
            && bgm.source_key == key
            && bgm.source_path == path
        {
            self.last_active_source_key = Some(key);
            bgm.set_control(Some(gain), Some(false));
            return;
        }
        if self.bgm_pending_key.as_deref() == Some(key.as_str()) {
            return;
        }
        let fresh_arrival = self.last_active_source_key.as_deref() != Some(key.as_str());
        self.last_active_source_key = Some(key.clone());
        let main_track = match &kind {
            MusicSourceKind::Theme(id) if fresh_arrival => models(cx)
                .library
                .read(cx)
                .preview_audio_main_track(id)
                .map(str::to_owned),
            _ => None,
        };
        let allow_resume = main_track.is_none();
        if !allow_resume {
            self.saved_positions.remove(&key);
        }
        self.bgm_failures = 0;
        self.stop_bgm(true);
        self.bgm_pending_key = Some(key.clone());
        let settle = Duration::from_millis(if is_theme { 120 } else { BGM_SETTLE_MS });
        self.bgm_settle = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(settle).await;
            this.update(cx, |this, cx| {
                this.bgm_pending_key = None;
                this.spawn_bgm(
                    bgm::BgmSpawn {
                        source_key: key,
                        source_path: path,
                        label,
                        kind,
                        allow_resume,
                        main_track,
                    },
                    cx,
                );
            })
            .ok();
        }));
        cx.notify();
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
