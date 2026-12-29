//! Background music (collection, library global, and game-page/preview theme)
//! lifecycle powered by the PCM [`MusicStream`] envelope engine.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Once, Weak};
use std::time::{Duration, Instant};

use gpui_kit::{App, Context, SharedString};
use irori_core::settings::AmbientMediaPrefs;
use irori_services::media::{MusicEvent, MusicStream};
use once_cell::sync::Lazy;
use parking_lot::Mutex;

use crate::state::{backend, run_infallible};

use super::queue::{BgmSource, FolderQueue, SavedPos};
use super::{AmbientMediaController, MAX_FOLDER_QUEUES, MAX_SAVED_POSITIONS, MusicSourceKind};

type StreamSlot = Arc<Mutex<Option<MusicStream>>>;

static ACTIVE_BGM_SLOT: Lazy<Mutex<Weak<Mutex<Option<MusicStream>>>>> =
    Lazy::new(|| Mutex::new(Weak::new()));
static STOP_HOOK_ONCE: Once = Once::new();

pub(super) fn register_media_tuning_stop_hook() {
    STOP_HOOK_ONCE.call_once(|| {
        irori_services_media_tuning::register_sound_pack_invalidate_hook(Arc::new(
            stop_bgm_immediate_global,
        ));
    });
}

/// Immediately stop the active BGM stream (zero fade-out) from any thread so
/// OS file handles close synchronously before trial discard or pack uninstall.
pub fn stop_bgm_immediate_global() {
    let slot = ACTIVE_BGM_SLOT.lock().upgrade();
    if let Some(slot) = slot
        && let Some(stream) = slot.lock().take()
    {
        stream.stop_immediate();
    }
}

pub(super) struct ActiveBgm {
    pub(super) source_key: String,
    pub(super) source_path: PathBuf,
    pub(super) label: SharedString,
    pub(super) track: PathBuf,
    pub(super) is_folder: bool,
    pub(super) track_count: usize,
    pub(super) kind: MusicSourceKind,
    pub(super) started_at: Instant,
    pub(super) offset: Duration,
    pub(super) duration: Option<Duration>,
    pub(super) stream: StreamSlot,
    pub(super) generation: u64,
}

impl ActiveBgm {
    pub(super) fn set_control(&self, volume: Option<f32>, paused: Option<bool>) -> bool {
        if let Some(stream) = self.stream.lock().as_ref() {
            stream.set_control(volume, paused);
            return true;
        }
        false
    }
}

impl AmbientMediaController {
    pub(super) fn schedule_bgm(
        &mut self,
        key: String,
        path: PathBuf,
        label: SharedString,
        kind: MusicSourceKind,
        cx: &mut Context<Self>,
    ) {
        let is_theme = matches!(kind, MusicSourceKind::Theme(_));
        let fresh_arrival = self.last_active_source_key.as_deref() != Some(key.as_str());
        self.last_active_source_key = Some(key.clone());
        let main_track = match &kind {
            MusicSourceKind::Theme(id) if fresh_arrival => crate::models::models(cx)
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
        let settle = Duration::from_millis(if is_theme { 120 } else { super::BGM_SETTLE_MS });
        self.bgm_settle = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(settle).await;
            this.update(cx, |this, cx| {
                this.bgm_pending_key = None;
                this.spawn_bgm(
                    BgmSpawn {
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

    pub fn next_track(&mut self, cx: &mut Context<Self>) {
        self.step_track(true, cx);
    }

    pub fn prev_track(&mut self, cx: &mut Context<Self>) {
        self.step_track(false, cx);
    }

    fn step_track(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(bgm) = self.bgm.as_ref() else {
            return;
        };
        if !bgm.is_folder || bgm.track_count < 2 {
            return;
        }
        let key = bgm.source_key.clone();
        let path = bgm.source_path.clone();
        let label = bgm.label.clone();
        let kind = bgm.kind.clone();
        self.saved_positions.remove(&key);
        let allow_resume = if forward {
            false
        } else if let Some(prev) = self
            .folder_queues
            .get_mut(&path)
            .and_then(|q| q.prev_track())
        {
            self.saved_positions.insert(
                key.clone(),
                SavedPos {
                    track: prev,
                    offset: Duration::ZERO,
                    duration: None,
                },
            );
            true
        } else {
            false
        };
        self.bgm_failures = 0;
        self.stop_bgm(false);
        self.spawn_bgm(
            BgmSpawn {
                source_key: key,
                source_path: path,
                label,
                kind,
                allow_resume,
                main_track: None,
            },
            cx,
        );
    }

    pub(super) fn desired_bgm(
        &self,
        prefs: &AmbientMediaPrefs,
    ) -> Option<(BgmSource, PathBuf, SharedString)> {
        if self.audio_suppressed() {
            return None;
        }
        self.desired_bgm_ignoring_mute(prefs)
    }

    /// Never start background music because a game opened. Only continue an
    /// existing file/folder selection, including a skip or natural track end.
    pub(super) fn keep_music_queue(&mut self, prefs: &AmbientMediaPrefs) -> bool {
        if self.intro_active || self.audio_suppressed_ignoring_mute() || !self.in_music_scope(prefs)
        {
            return false;
        }
        if self.game_music.is_none()
            && let Some(current) = &self.bgm
        {
            let source = match current.kind {
                MusicSourceKind::Global => BgmSource::Global,
                MusicSourceKind::Collection => {
                    let Some((category, _, _)) = &self.collection_target else {
                        return false;
                    };
                    BgmSource::Collection(category.clone())
                }
                _ => return false,
            };
            if current.source_key == source.key() {
                self.game_music =
                    Some((source, current.source_path.clone(), current.label.clone()));
            }
        }
        self.game_music
            .as_ref()
            .is_some_and(|(source, path, _)| match source {
                BgmSource::Global => prefs
                    .global_music_path()
                    .is_some_and(|p| Path::new(p) == path),
                BgmSource::Collection(id) => {
                    prefs.collection_music
                        && self
                            .collection_target
                            .as_ref()
                            .is_some_and(|(cat, p, _)| id == cat && path == p)
                }
                _ => false,
            })
    }

    pub(super) fn desired_bgm_ignoring_mute(
        &self,
        prefs: &AmbientMediaPrefs,
    ) -> Option<(BgmSource, PathBuf, SharedString)> {
        if self.is_blocked_by_scene() && !self.audio_suppressed_ignoring_mute() {
            return self.game_music.clone();
        }
        if !self.surface_allows_music(prefs) || self.audio_suppressed_ignoring_mute() {
            return None;
        }
        if self.preview.as_ref().is_some_and(|p| p.has_audio) {
            return None;
        }
        if prefs.theme_music
            && let Some((id, path, label)) = &self.game_page_audio
        {
            return Some((BgmSource::Theme(id.clone()), path.clone(), label.clone()));
        }
        if prefs.theme_music
            && prefs.preview_sound
            && let Some((id, path, label)) = &self.preview_theme_audio
        {
            return Some((BgmSource::Theme(id.clone()), path.clone(), label.clone()));
        }
        if self.theme_handoff_hold {
            return None;
        }
        if prefs.collection_music
            && let Some((cat, path, label)) = &self.collection_target
        {
            return Some((
                BgmSource::Collection(cat.clone()),
                path.clone(),
                label.clone(),
            ));
        }
        if let Some(global) = prefs.global_music_path() {
            let path = PathBuf::from(global);
            let label = path
                .file_name()
                .map(|n| SharedString::from(n.to_string_lossy().into_owned()))
                .unwrap_or_else(|| SharedString::from("Library music"));
            return Some((BgmSource::Global, path, label));
        }
        if self.pack_ambient_enabled
            && let Some((id, path, label)) = &self.pack_ambient
        {
            return Some((
                BgmSource::PackAmbient(id.clone()),
                path.clone(),
                label.clone(),
            ));
        }
        None
    }

    pub(super) fn effective_music_gain(&self, prefs: &AmbientMediaPrefs) -> f32 {
        (prefs.music_gain() * self.duck_factor).clamp(0.0, 1.0)
    }

    fn clear_bgm_tasks(&mut self) {
        self.bgm_settle = None;
        self.bgm_task = None;
        self.bgm_pending_key = None;
        self.bgm_gen += 1;
    }

    /// Immediately stop any active BGM stream with zero fade-out so OS file
    /// handles release synchronously on Windows.
    pub fn stop_bgm_immediate(&mut self) {
        self.clear_bgm_tasks();
        if let Some(bgm) = self.bgm.take()
            && let Some(stream) = bgm.stream.lock().take()
        {
            stream.stop_immediate();
        }
        stop_bgm_immediate_global();
    }

    pub(super) fn stop_bgm(&mut self, save_pos: bool) {
        self.clear_bgm_tasks();
        // Dropping `ActiveBgm` drops `MusicStream`, triggering a 0.6 s fade-out.
        if let Some(bgm) = self.bgm.take()
            && save_pos
        {
            let elapsed = bgm.offset + bgm.started_at.elapsed();
            let offset = match bgm.duration {
                Some(d) if !d.is_zero() => {
                    Duration::from_secs_f64(elapsed.as_secs_f64() % d.as_secs_f64())
                }
                _ => elapsed,
            };
            if self.saved_positions.len() >= MAX_SAVED_POSITIONS {
                self.saved_positions.clear();
            }
            self.saved_positions.insert(
                bgm.source_key,
                SavedPos {
                    track: bgm.track,
                    offset,
                    duration: bgm.duration,
                },
            );
        }
    }

    pub(super) fn spawn_bgm(&mut self, req: BgmSpawn, cx: &mut Context<Self>) {
        let BgmSpawn {
            source_key,
            source_path,
            label,
            kind,
            allow_resume,
            main_track,
        } = req;
        if cfg!(test) {
            return;
        }
        let prefs = Self::prefs(cx);
        if self
            .desired_bgm(&prefs)
            .is_none_or(|(s, p, _)| s.key() != source_key || p != source_path)
        {
            return;
        }
        self.bgm_gen += 1;
        let generation = self.bgm_gen;
        let saved = allow_resume
            .then(|| self.saved_positions.get(&source_key).cloned())
            .flatten();
        let b = backend(cx);
        let probe_path = source_path.clone();
        let cached_queue = self.folder_queues.get(&source_path).cloned();
        // A chosen file may have been deleted since the last visit.
        let refresh_for_main = main_track.is_some();
        let resolve = run_infallible(cx, async move {
            let probe = b.probe_local_media(probe_path.clone()).await;
            let tracks = if probe.is_dir {
                match cached_queue {
                    Some(q) if !q.tracks().is_empty() && !refresh_for_main => q.into_tracks(),
                    _ => b.list_audio_folder(probe_path).await,
                }
            } else {
                Vec::new()
            };
            (probe, tracks)
        });
        let pump = cx.spawn(async move |this, cx| {
            let Some((probe, tracks)) = resolve.await else {
                return;
            };
            if !probe.exists || (probe.is_dir && tracks.is_empty()) {
                return;
            }
            let picked = this
                .update(cx, |this, cx| {
                    this.pick_bgm_track(
                        BgmPick {
                            generation,
                            source_key: &source_key,
                            source_path: &source_path,
                            label: &label,
                            kind: kind.clone(),
                            is_dir: probe.is_dir,
                            probed_duration: probe.duration,
                            tracks,
                            saved: saved.as_ref(),
                            main_track: main_track.as_deref(),
                        },
                        cx,
                    )
                })
                .ok()
                .flatten();
            let Some((track, start, loop_single, volume, paused, is_dir, track_count)) = picked
            else {
                return;
            };
            let b = cx.update(|cx| backend(cx));
            let dur_task = if is_dir {
                let b2 = b.clone();
                let t2 = track.clone();
                Some(cx.update(|cx| {
                    run_infallible(cx, async move { b2.probe_local_media(t2).await.duration })
                }))
            } else {
                None
            };
            let mut stream = b.play_music_pcm(track, start, loop_single, volume, paused);
            let (_dummy_tx, dummy_rx) = tokio::sync::mpsc::channel(1);
            let mut events = std::mem::replace(&mut stream.events, dummy_rx);
            let ok = this
                .update(cx, |this, _| {
                    if let Some(b) = &mut this.bgm
                        && b.generation == generation
                    {
                        *b.stream.lock() = Some(stream);
                        *ACTIVE_BGM_SLOT.lock() = Arc::downgrade(&b.stream);
                        b.started_at = Instant::now();
                        return true;
                    }
                    false
                })
                .unwrap_or(false);
            if !ok {
                return;
            }
            if let Some(dt) = dur_task
                && let Some(Some(d)) = dt.await
            {
                this.update(cx, |this, _| {
                    if let Some(b) = &mut this.bgm
                        && b.generation == generation
                    {
                        b.duration = Some(d);
                    }
                })
                .ok();
            }
            while let Some(ev) = events.recv().await {
                match ev {
                    MusicEvent::Started => {
                        this.update(cx, |this, _| {
                            if this
                                .bgm
                                .as_ref()
                                .is_some_and(|b| b.generation == generation)
                            {
                                this.bgm_failures = 0;
                            }
                        })
                        .ok();
                    }
                    MusicEvent::Ended => {
                        this.update(cx, |this, cx| {
                            if this
                                .bgm
                                .as_ref()
                                .is_some_and(|b| b.generation == generation)
                            {
                                this.restart_bgm(&source_key, &source_path, &label, &kind, cx);
                            }
                        })
                        .ok();
                        break;
                    }
                    MusicEvent::Failed(_) => {
                        this.update(cx, |this, cx| {
                            if this.bgm.as_ref().is_none_or(|b| b.generation != generation) {
                                return;
                            }
                            this.bgm_failures += 1;
                            if is_dir && this.bgm_failures < track_count {
                                this.restart_bgm(&source_key, &source_path, &label, &kind, cx);
                            } else {
                                this.clear_bgm_gen(generation, cx);
                            }
                        })
                        .ok();
                        break;
                    }
                }
            }
        });
        self.bgm_task = Some(pump);
    }

    pub(super) fn pick_bgm_track(
        &mut self,
        p: BgmPick<'_>,
        cx: &mut Context<Self>,
    ) -> Option<(PathBuf, Duration, bool, f32, bool, bool, usize)> {
        let BgmPick {
            generation,
            source_key,
            source_path,
            label,
            kind,
            is_dir,
            probed_duration,
            tracks,
            saved,
            main_track,
        } = p;
        if self.bgm_gen != generation {
            return None;
        }
        let (track, start, duration, track_count) = if is_dir {
            if self.folder_queues.len() >= MAX_FOLDER_QUEUES {
                self.folder_queues.clear();
            }
            let q = self
                .folder_queues
                .entry(source_path.clone())
                .or_insert_with(|| FolderQueue::new(tracks.clone()));
            if q.tracks() != tracks {
                *q = FolderQueue::new(tracks);
            }
            if let Some(main) = main_track {
                let t = q.start_with_main_track(main)?;
                (t, Duration::ZERO, None, q.tracks().len())
            } else if let Some(s) = saved.filter(|s| q.tracks().contains(&s.track)) {
                (s.track.clone(), s.offset, s.duration, q.tracks().len())
            } else {
                let t = q.next_track()?;
                (t, Duration::ZERO, None, q.tracks().len())
            }
        } else {
            let s = saved.filter(|s| &s.track == source_path);
            let start = s.map(|x| x.offset).unwrap_or(Duration::ZERO);
            (source_path.clone(), start, probed_duration, 1)
        };
        let stem = track
            .file_stem()
            .map(|st| st.to_string_lossy().into_owned())
            .filter(|s| !s.trim().is_empty());
        let display_label = match (is_dir, source_key == "global", stem) {
            (false, true, Some(st)) => SharedString::from(st),
            (_, _, Some(st)) if !st.eq_ignore_ascii_case(label.as_ref()) => {
                SharedString::from(format!("{label} · {st}"))
            }
            _ => label.clone(),
        };
        let loop_single = !is_dir && start.is_zero();
        let prefs = Self::prefs(cx);
        let gain = self.effective_music_gain(&prefs);
        self.paused_pill = None;
        self.bgm = Some(ActiveBgm {
            source_key: source_key.to_string(),
            source_path: source_path.clone(),
            label: display_label,
            track: track.clone(),
            is_folder: is_dir,
            track_count,
            kind,
            started_at: Instant::now(),
            offset: start,
            duration,
            stream: Arc::new(Mutex::new(None)),
            generation,
        });
        cx.notify();
        Some((
            track,
            start,
            loop_single,
            gain,
            self.session_muted,
            is_dir,
            track_count,
        ))
    }

    fn restart_bgm(
        &mut self,
        key: &str,
        path: &Path,
        label: &SharedString,
        kind: &MusicSourceKind,
        cx: &mut Context<Self>,
    ) {
        self.saved_positions.remove(key);
        self.bgm = None;
        self.spawn_bgm(
            BgmSpawn {
                source_key: key.to_string(),
                source_path: path.to_path_buf(),
                label: label.clone(),
                kind: kind.clone(),
                allow_resume: false,
                main_track: None,
            },
            cx,
        );
    }

    fn clear_bgm_gen(&mut self, generation: u64, cx: &mut Context<Self>) {
        if self
            .bgm
            .as_ref()
            .is_some_and(|b| b.generation == generation)
        {
            self.bgm = None;
            cx.notify();
        }
    }

    pub(super) fn surface_allows_music(&self, prefs: &AmbientMediaPrefs) -> bool {
        !self.is_blocked_by_scene() && self.in_music_scope(prefs)
    }

    fn in_music_scope(&self, prefs: &AmbientMediaPrefs) -> bool {
        match self.active_surface {
            Some(super::Surface::Desktop) => {
                self.route_allows_desktop && prefs.scope.allows_desktop()
            }
            Some(super::Surface::BigPicture) => prefs.scope.allows_big_picture(),
            None => false,
        }
    }

    pub(super) fn prefs(cx: &App) -> AmbientMediaPrefs {
        crate::models::models(cx)
            .settings
            .read(cx)
            .app
            .ambient_media
            .clone()
    }
}

pub(super) struct BgmSpawn {
    pub(super) source_key: String,
    pub(super) source_path: PathBuf,
    pub(super) label: SharedString,
    pub(super) kind: MusicSourceKind,
    pub(super) allow_resume: bool,
    pub(super) main_track: Option<String>,
}

pub(super) struct BgmPick<'a> {
    pub(super) generation: u64,
    pub(super) source_key: &'a str,
    pub(super) source_path: &'a PathBuf,
    pub(super) label: &'a SharedString,
    pub(super) kind: MusicSourceKind,
    pub(super) is_dir: bool,
    pub(super) probed_duration: Option<Duration>,
    pub(super) tracks: Vec<PathBuf>,
    pub(super) saved: Option<&'a SavedPos>,
    pub(super) main_track: Option<&'a str>,
}
