//! Reusable local video and music picker helpers shared by game and collection
//! dialogs (`EditGameDialog`, `SideloadDialog`, `CollectionDialog`, `SmartEditor`,
//! and `CategoriesDialog`).
//!
//! Remembers `last_video_dir` and `last_music_dir` in `AppSettings::ambient_media`,
//! supports drag-and-drop (`ExternalPaths`), and routes inline `Play` / `Stop`
//! auditions through [`crate::ambient_media::controller`].

use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::ambient_media::{self, display_name};
use crate::components::dialog_controls::{DialogBtnExt as _, icon_btn};
use crate::components::{
    CapsuleBtnVariant, MusicCapsuleVisual, Pill, PillTone, TrackSelectFn, TrackSelectLabels,
    ffmpeg_hint_banner, media_card_body_text, media_card_shell, media_card_thumb_frame,
    music_capsule_shell, track_select,
};
use crate::i18n::{t, t_args};
use crate::{backend, models};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, PathPromptOptions, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, StyledImage as _, Window, div,
};
use irori_services::media::{FfmpegStatus, LocalMediaRequest, MediaProbe};
use irori_settings_schema::{AUDIO_EXTENSIONS, AmbientMediaPrefs, VIDEO_EXTENSIONS};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Video,
    Audio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaOrigin {
    Custom,
    ScreenScraper,
}

#[derive(Debug, Clone, Default)]
pub struct SlotProbe {
    pub path: String,
    pub info: Option<MediaProbe>,
    pub poster: Option<String>,
    pub tracks: Vec<String>,
}

/// Probe a local media slot off the UI thread, loading poster frames for videos
/// and sorted track filenames for audio folders.
pub async fn probe_slot(
    b: irori_services::Backend,
    kind: MediaKind,
    path: PathBuf,
) -> (MediaProbe, Option<String>, Vec<String>) {
    let info = b.metadata.probe_local_media(path.clone()).await;
    let poster = if kind == MediaKind::Video && info.exists {
        b.metadata
            .video_poster(path.clone())
            .await
            .ok()
            .map(|x| x.to_string_lossy().into_owned())
    } else {
        None
    };
    let tracks = if kind == MediaKind::Audio && info.is_dir {
        b.metadata
            .list_audio_folder(path)
            .await
            .into_iter()
            .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .collect()
    } else {
        Vec::new()
    };
    (info, poster, tracks)
}

pub fn is_video_path(path: &Path) -> bool {
    has_ext(path, VIDEO_EXTENSIONS)
}

pub fn is_audio_path(path: &Path) -> bool {
    has_ext(path, AUDIO_EXTENSIONS)
}

fn has_ext(path: &Path, allowed: &[&str]) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| allowed.iter().any(|ext| ext.eq_ignore_ascii_case(e)))
}

/// Persist changes to `AppSettings::ambient_media` off the UI thread.
pub fn persist_ambient(cx: &App, f: impl FnOnce(&mut AmbientMediaPrefs) + Send + 'static) {
    let b = backend(cx);
    crate::state::run_infallible(cx, async move {
        b.settings.update_app(move |s| f(&mut s.ambient_media))
    })
    .detach();
}

pub fn remember_dir(kind: MediaKind, picked: &Path, is_dir: bool, cx: &App) {
    let dir = if is_dir {
        Some(picked.to_path_buf())
    } else {
        picked.parent().map(Path::to_path_buf)
    };
    let Some(dir) = dir else { return };
    let dir_str = dir.to_string_lossy().into_owned();
    persist_ambient(cx, move |p| match kind {
        MediaKind::Video => p.last_video_dir = Some(dir_str),
        MediaKind::Audio => p.last_music_dir = Some(dir_str),
    });
}

fn start_dir(kind: MediaKind, cx: &App) -> Option<PathBuf> {
    let prefs = &models(cx).settings.read(cx).app.ambient_media;
    let raw = match kind {
        MediaKind::Video => prefs.last_video_dir.as_deref(),
        MediaKind::Audio => prefs.last_music_dir.as_deref(),
    }?;
    let p = PathBuf::from(raw);
    p.is_dir().then_some(p)
}

pub fn pick_media_file(
    kind: MediaKind,
    prompt: SharedString,
    cx: &mut App,
) -> impl Future<Output = Option<PathBuf>> + use<> {
    let dir = start_dir(kind, cx);
    let rx = cx.prompt_for_paths_in_dir(
        PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt),
        },
        dir,
    );
    async move { rx.await.ok()?.ok()??.into_iter().next() }
}

pub fn pick_music_folder(
    prompt: SharedString,
    cx: &mut App,
) -> impl Future<Output = Option<PathBuf>> + use<> {
    let dir = start_dir(MediaKind::Audio, cx);
    let rx = cx.prompt_for_paths_in_dir(
        PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt),
        },
        dir,
    );
    async move { rx.await.ok()?.ok()??.into_iter().next() }
}

pub(crate) fn audition_request(kind: MediaKind, path: &str, vol: f32) -> LocalMediaRequest {
    match kind {
        MediaKind::Video => LocalMediaRequest {
            video_path: Some(PathBuf::from(path)),
            audio_path: None,
            width: 640,
            start: Duration::ZERO,
            volume: Some(vol),
            loop_single: true,
            fade_in_ms: 200,
            prewarm_silence_ms: 0,
        },
        MediaKind::Audio => LocalMediaRequest {
            video_path: None,
            audio_path: Some(PathBuf::from(path)),
            width: 0,
            start: Duration::ZERO,
            volume: Some(vol),
            loop_single: false,
            fade_in_ms: 200,
            prewarm_silence_ms: 0,
        },
    }
}

fn toggle_audition_media(
    kind: MediaKind,
    path: &str,
    main_track: Option<String>,
    label: SharedString,
    cx: &mut App,
) {
    let ctrl = ambient_media::controller(cx);
    let already = ctrl.read(cx).audition_label().is_some_and(|l| l == &label);
    if already {
        ambient_media::stop_audition(cx);
        return;
    }
    let prefs = &models(cx).settings.read(cx).app.ambient_media;
    let vol = match kind {
        MediaKind::Video => prefs.preview_gain(),
        MediaKind::Audio => prefs.music_gain(),
    };
    let req = audition_request(kind, path, vol);
    ctrl.update(cx, |this, cx| {
        this.start_audition_with_main_track(req, label, main_track, cx)
    });
}

pub fn toggle_audition_file(path: &str, label: SharedString, cx: &mut App) {
    toggle_audition_file_with_track(path, None, label, cx);
}

pub fn toggle_audition_file_with_track(
    path: &str,
    main_track: Option<String>,
    label: SharedString,
    cx: &mut App,
) {
    let kind = if is_video_path(Path::new(path)) {
        MediaKind::Video
    } else {
        MediaKind::Audio
    };
    toggle_audition_media(kind, path, main_track, label, cx);
}

pub fn track_count_label(count: usize) -> SharedString {
    let s = count.to_string();
    let key = if count == 1 {
        "library.media.tracks_one"
    } else {
        "library.media.tracks_other"
    };
    t_args(key, &[("count", s.as_str())])
}

pub fn format_duration(d: Duration) -> String {
    let secs = d.as_secs();
    format!("{}:{:02}", secs / 60, secs % 60)
}

pub fn missing_badge(id: &'static str, _cx: &App) -> AnyElement {
    let tip = t("library.media.missing_tip");
    div()
        .id(id)
        .child(Pill::tonal(t("library.media.missing"), PillTone::Warning))
        .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
        .into_any_element()
}

pub fn first_music_drop(paths: &[PathBuf]) -> Option<(PathBuf, bool)> {
    for p in paths {
        if p.is_dir() {
            return Some((p.clone(), true));
        }
        if is_audio_path(p) {
            return Some((p.clone(), false));
        }
    }
    None
}

/// Apply dropped files/folders to `video` and `audio` slots, returning true if anything matched.
pub fn apply_media_drop(
    paths: &[PathBuf],
    video: &mut Option<String>,
    audio: &mut Option<String>,
    main_track: &mut Option<String>,
    cx: &App,
) -> bool {
    let mut changed = false;
    for path in paths {
        if path.is_dir() {
            remember_dir(MediaKind::Audio, path, true, cx);
            let next = Some(path.to_string_lossy().into_owned());
            if *audio != next {
                *audio = next;
                *main_track = None;
            }
            changed = true;
        } else if is_video_path(path) {
            remember_dir(MediaKind::Video, path, false, cx);
            *video = Some(path.to_string_lossy().into_owned());
            changed = true;
        } else if is_audio_path(path) {
            remember_dir(MediaKind::Audio, path, false, cx);
            let next = Some(path.to_string_lossy().into_owned());
            if *audio != next {
                *audio = next;
                *main_track = None;
            }
            changed = true;
        }
    }
    changed
}

/// Compact inline hint when `ffmpeg` is missing, with a Windows download action.
pub fn render_ffmpeg_hint(
    status: Option<FfmpegStatus>,
    installing: bool,
    on_download: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Option<AnyElement> {
    let st = status.filter(|s| !s.found)?;
    Some(ffmpeg_hint_banner(
        st.can_download,
        installing,
        t("library.media.ffmpeg_missing"),
        t("library.media.ffmpeg_download"),
        on_download,
        cx,
    ))
}

pub struct MediaCardSpec<'a> {
    pub id_prefix: &'static str,
    pub kind: MediaKind,
    pub title: SharedString,
    pub path: Option<&'a str>,
    pub origin: MediaOrigin,
    pub probe: Option<&'a MediaProbe>,
    pub poster: Option<&'a str>,
    pub can_clear: bool,
    pub tracks: &'a [String],
    pub main_track: Option<&'a str>,
    pub on_main_track: Option<TrackSelectFn>,
}

pub type MediaClickFn = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub struct MusicCapsuleSpec<'a> {
    pub id_prefix: &'static str,
    pub path: Option<&'a str>,
    pub track_count: Option<usize>,
    pub missing: bool,
}

struct MediaCardFooterState<'a> {
    active_path: Option<&'a str>,
    missing: bool,
    empty_folder: bool,
    aud_label: SharedString,
    playing: bool,
}

fn render_media_card_footer(
    spec: &MediaCardSpec<'_>,
    state: MediaCardFooterState<'_>,
    on_browse: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_browse_folder: Option<MediaClickFn>,
    on_clear: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let MediaCardFooterState {
        active_path,
        missing,
        empty_folder,
        aud_label,
        playing,
    } = state;
    if let Some(p) = active_path {
        let p_str = p.to_string();
        let main_track = spec.main_track.map(str::to_owned);
        let can_play = !missing && !empty_folder;
        let kind = spec.kind;
        let play_btn = Button::new(SharedString::from(format!("{}-play", spec.id_prefix)))
            .small()
            .rounded_full()
            .flex_1()
            .icon(if playing {
                IconName::Square
            } else {
                IconName::Play
            })
            .label(if playing {
                t("library.media.stop")
            } else {
                t("library.media.play")
            })
            .disabled(!can_play)
            .on_click(move |_, _, cx| {
                toggle_audition_media(kind, &p_str, main_track.clone(), aud_label.clone(), cx)
            });
        h_flex()
            .w_full()
            .items_center()
            .gap_1()
            .child(play_btn)
            .child(
                icon_btn(
                    SharedString::from(format!("{}-browse", spec.id_prefix)),
                    IconName::File,
                    t("library.media.file"),
                    on_browse,
                )
                .with_variant(CapsuleBtnVariant::Outline)
                .with_compact(),
            )
            .when_some(on_browse_folder, |row, cb| {
                row.child(
                    icon_btn(
                        SharedString::from(format!("{}-folder", spec.id_prefix)),
                        IconName::FolderOpen,
                        t("library.media.folder"),
                        move |e, w, cx| cb(e, w, cx),
                    )
                    .with_variant(CapsuleBtnVariant::Outline)
                    .with_compact(),
                )
            })
            .when(spec.can_clear, |row| {
                row.child(
                    icon_btn(
                        SharedString::from(format!("{}-clear", spec.id_prefix)),
                        IconName::Close,
                        t("library.edit.action_clear"),
                        move |e, w, cx| {
                            ambient_media::stop_audition(cx);
                            on_clear(e, w, cx);
                        },
                    )
                    .with_compact(),
                )
            })
            .into_any_element()
    } else {
        h_flex()
            .w_full()
            .items_center()
            .gap_1()
            .child(
                Button::new(SharedString::from(format!("{}-browse", spec.id_prefix)))
                    .small()
                    .outline()
                    .rounded_full()
                    .flex_1()
                    .icon(IconName::File)
                    .label(t("library.media.file"))
                    .on_click(on_browse),
            )
            .when_some(on_browse_folder, |row, cb| {
                row.child(
                    Button::new(SharedString::from(format!("{}-folder", spec.id_prefix)))
                        .small()
                        .outline()
                        .rounded_full()
                        .flex_1()
                        .icon(IconName::FolderOpen)
                        .label(t("library.media.folder"))
                        .on_click(move |e, w, cx| cb(e, w, cx)),
                )
            })
            .into_any_element()
    }
}

fn render_media_card_body(
    spec: &MediaCardSpec<'_>,
    missing: bool,
    audition: Option<&SharedString>,
    file_name: Option<SharedString>,
    empty_hint: SharedString,
    right_meta: Option<SharedString>,
    cx: &mut App,
) -> AnyElement {
    let live_frame = (spec.kind == MediaKind::Video)
        .then_some(audition)
        .flatten()
        .and_then(|label| {
            ambient_media::try_controller(cx).and_then(|ctrl| ctrl.read(cx).audition_frame(label))
        })
        .map(|frame| {
            gpui_kit::img(frame)
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element()
        });
    let thumb = live_frame.or_else(|| {
        (spec.kind == MediaKind::Video && !missing)
            .then_some(spec.poster)
            .flatten()
            .and_then(|p| {
                crate::components::art_img(p, 320, false, cx).map(|i| {
                    i.size_full()
                        .object_fit(ObjectFit::Cover)
                        .into_any_element()
                })
            })
    });
    if let Some(img_el) = thumb {
        media_card_thumb_frame(img_el, right_meta, cx)
    } else {
        media_card_body_text(file_name, empty_hint, right_meta, cx)
    }
}

/// Compact card for `Preview video` or `Theme music` inside `EditGameDialog` / `SideloadDialog`.
pub fn render_media_card(
    spec: MediaCardSpec<'_>,
    on_browse: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_browse_folder: Option<MediaClickFn>,
    on_clear: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &mut App,
) -> AnyElement {
    let icon = match spec.kind {
        MediaKind::Video => IconName::Video,
        MediaKind::Audio => IconName::Music,
    };
    let active_path = spec.path.map(str::trim).filter(|s| !s.is_empty());
    let missing = active_path.is_some() && spec.probe.is_some_and(|p| !p.exists);
    let is_dir = active_path.is_some() && spec.probe.is_some_and(|p| p.is_dir);
    let empty_folder = is_dir && spec.probe.is_some_and(|p| p.track_count == 0);
    let badge = if missing {
        Some(missing_badge(spec.id_prefix, cx))
    } else if empty_folder {
        Some(Pill::tonal(t("library.media.empty_folder"), PillTone::Warning).into_any_element())
    } else if is_dir {
        Some(Pill::tonal(t("library.media.badge_folder"), PillTone::Primary).into_any_element())
    } else if active_path.is_some() {
        Some(match spec.origin {
            MediaOrigin::Custom => {
                Pill::tonal(t("library.edit.badge_custom"), PillTone::Primary).into_any_element()
            }
            MediaOrigin::ScreenScraper => {
                Pill::tonal("ScreenScraper".into(), PillTone::Info).into_any_element()
            }
        })
    } else {
        None
    };
    let aud_label = SharedString::from(format!("aud:{}", spec.id_prefix));
    let playing = ambient_media::try_controller(cx)
        .and_then(|e| e.read(cx).audition_label().cloned())
        .is_some_and(|l| l == aud_label);
    let file_name = active_path.map(|p| display_name(Path::new(p)));
    let right_meta: Option<SharedString> = if is_dir {
        spec.probe.map(|p| track_count_label(p.track_count))
    } else {
        spec.probe
            .and_then(|p| p.duration)
            .map(|d| SharedString::from(format_duration(d)))
    };
    let empty_hint = match spec.kind {
        MediaKind::Video => t("library.media.drop_video_hint"),
        MediaKind::Audio => t("library.media.drop_audio_hint"),
    };
    let footer = render_media_card_footer(
        &spec,
        MediaCardFooterState {
            active_path,
            missing,
            empty_folder,
            aud_label: aud_label.clone(),
            playing,
        },
        on_browse,
        on_browse_folder,
        on_clear,
    );
    let body = render_media_card_body(
        &spec,
        missing,
        playing.then_some(&aud_label),
        file_name,
        empty_hint,
        right_meta,
        cx,
    );
    let picker = (spec.kind == MediaKind::Audio && is_dir && spec.tracks.len() >= 2)
        .then_some(spec.on_main_track)
        .flatten()
        .map(|on_select| {
            track_select(
                spec.id_prefix,
                spec.tracks,
                spec.main_track,
                TrackSelectLabels {
                    title: t("library.media.main_track"),
                    none_shuffle: t("library.media.main_track_none"),
                },
                on_select,
                cx,
            )
        });

    media_card_shell(
        active_path.is_some(),
        missing || empty_folder,
        icon,
        spec.title,
        badge,
        cx,
    )
    .child(body)
    .children(picker)
    .child(footer)
    .into_any_element()
}

/// Compact `Music picker` capsule for collection dialogs and global library music.
/// Returns a `Stateful<Div>` so callers can attach drag-and-drop handlers directly.
pub fn render_music_capsule(
    spec: MusicCapsuleSpec<'_>,
    on_pick_file: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_pick_folder: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_clear: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Stateful<gpui_kit::Div> {
    let MusicCapsuleSpec {
        id_prefix,
        path,
        track_count,
        missing,
    } = spec;
    let active = path.map(str::trim).filter(|s| !s.is_empty());
    let name = active.map(|p| display_name(Path::new(p)));
    let empty_folder = !missing && track_count == Some(0);
    let subtitle = if missing {
        Some(t("library.media.missing"))
    } else if empty_folder {
        Some(t("library.media.empty_folder"))
    } else {
        track_count.map(track_count_label)
    };
    let aud_label = SharedString::from(format!("aud-music:{id_prefix}"));
    let playing = ambient_media::try_controller(cx)
        .and_then(|e| e.read(cx).audition_label().cloned())
        .is_some_and(|l| l == aud_label);
    let play_btn = active.filter(|_| !missing && !empty_folder).map(|p| {
        let p = p.to_string();
        let lbl = aud_label.clone();
        icon_btn(
            SharedString::from(format!("{id_prefix}-play")),
            if playing {
                IconName::Square
            } else {
                IconName::Play
            },
            if playing {
                t("library.media.stop")
            } else {
                t("library.media.play")
            },
            move |_, _, cx| toggle_audition_file(&p, lbl.clone(), cx),
        )
        .with_compact()
        .into_any_element()
    });
    let clear_cb: Option<MediaClickFn> = active.map(|_| {
        Box::new(move |e: &ClickEvent, w: &mut Window, cx: &mut App| {
            ambient_media::stop_audition(cx);
            on_clear(e, w, cx);
        }) as MediaClickFn
    });
    music_capsule_shell(
        MusicCapsuleVisual {
            id_prefix,
            name,
            empty_label: t("library.media.no_track"),
            subtitle,
            warning: missing || empty_folder,
            file_label: t("library.media.file"),
            folder_label: t("library.media.folder"),
            clear_label: t("library.edit.action_clear"),
        },
        play_btn,
        on_pick_file,
        on_pick_folder,
        clear_cb,
        cx,
    )
}
