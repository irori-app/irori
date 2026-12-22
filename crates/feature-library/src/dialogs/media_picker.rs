//! Reusable local video and music picker helpers shared by game and collection
//! dialogs (`EditGameDialog`, `SideloadDialog`, `CollectionDialog`, `SmartEditor`,
//! and `CategoriesDialog`).
//!
//! Remembers `last_video_dir` and `last_music_dir` in `AppSettings::ambient_media`,
//! supports drag-and-drop (`ExternalPaths`), and routes inline `Play` / `Stop`
//! auditions through [`irori_ui::ambient_media::controller`].

use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    Disableable as _, Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, ExternalPaths, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, PathPromptOptions, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, StyledImage as _, Window, div, rems,
};
use irori_core::settings::{AUDIO_EXTENSIONS, AmbientMediaPrefs, VIDEO_EXTENSIONS};
use irori_services::media::{FfmpegStatus, LocalMediaRequest, MediaProbe};
use irori_ui::ambient_media::{self, display_name};
use irori_ui::components::{CapsuleBtnVariant, Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::icon_halo;
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use super::{CapsuleBtnExt as _, icon_btn, outline_btn};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MediaKind {
    Video,
    Audio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MediaOrigin {
    Custom,
    ScreenScraper,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct SlotProbe {
    pub(crate) path: String,
    pub(crate) info: Option<MediaProbe>,
    pub(crate) poster: Option<String>,
}

pub(crate) fn is_video_path(path: &Path) -> bool {
    has_ext(path, VIDEO_EXTENSIONS)
}

pub(crate) fn is_audio_path(path: &Path) -> bool {
    has_ext(path, AUDIO_EXTENSIONS)
}

fn has_ext(path: &Path, allowed: &[&str]) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| allowed.iter().any(|ext| ext.eq_ignore_ascii_case(e)))
}

/// Persist changes to `AppSettings::ambient_media` off the UI thread.
pub(crate) fn persist_ambient(cx: &App, f: impl FnOnce(&mut AmbientMediaPrefs) + Send + 'static) {
    let b = backend(cx);
    irori_ui::state::run_infallible(cx, async move {
        b.settings.update_app(move |s| f(&mut s.ambient_media))
    })
    .detach();
}

pub(crate) fn remember_dir(kind: MediaKind, picked: &Path, is_dir: bool, cx: &App) {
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

pub(crate) fn pick_media_file(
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

pub(crate) fn pick_music_folder(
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

pub(crate) fn toggle_audition_file(path: &str, label: SharedString, cx: &mut App) {
    let ctrl = ambient_media::controller(cx);
    let already = ctrl.read(cx).audition_label().is_some_and(|l| l == &label);
    if already {
        ambient_media::stop_audition(cx);
        return;
    }
    let vol = models(cx).settings.read(cx).app.ambient_media.music_gain();
    let req = LocalMediaRequest {
        video_path: None,
        audio_path: Some(PathBuf::from(path)),
        width: 0,
        start: Duration::ZERO,
        volume: Some(vol),
        loop_single: false,
        fade_in_ms: 200,
        prewarm_silence_ms: 0,
    };
    ctrl.update(cx, |this, cx| this.start_audition(req, label, cx));
}

pub(crate) fn track_count_label(count: usize) -> SharedString {
    let s = count.to_string();
    let key = if count == 1 {
        "library.media.tracks_one"
    } else {
        "library.media.tracks_other"
    };
    t_args(key, &[("count", s.as_str())])
}

pub(crate) fn format_duration(d: Duration) -> String {
    let secs = d.as_secs();
    format!("{}:{:02}", secs / 60, secs % 60)
}

pub(crate) fn missing_badge(id: &'static str, _cx: &App) -> AnyElement {
    let tip = t("library.media.missing_tip");
    div()
        .id(id)
        .child(Pill::tonal(t("library.media.missing"), PillTone::Warning))
        .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
        .into_any_element()
}

pub(crate) fn first_music_drop(paths: &[PathBuf]) -> Option<(PathBuf, bool)> {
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
pub(crate) fn apply_media_drop(
    paths: &[PathBuf],
    video: &mut Option<String>,
    audio: &mut Option<String>,
    cx: &App,
) -> bool {
    let mut changed = false;
    for path in paths {
        if path.is_dir() {
            remember_dir(MediaKind::Audio, path, true, cx);
            *audio = Some(path.to_string_lossy().into_owned());
            changed = true;
        } else if is_video_path(path) {
            remember_dir(MediaKind::Video, path, false, cx);
            *video = Some(path.to_string_lossy().into_owned());
            changed = true;
        } else if is_audio_path(path) {
            remember_dir(MediaKind::Audio, path, false, cx);
            *audio = Some(path.to_string_lossy().into_owned());
            changed = true;
        }
    }
    changed
}

/// Compact inline hint when `ffmpeg` is missing, with a Windows download action.
pub(crate) fn render_ffmpeg_hint(
    status: Option<FfmpegStatus>,
    installing: bool,
    on_download: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Option<AnyElement> {
    let st = status?;
    if st.found {
        return None;
    }
    let c = UiColors::of(cx);
    Some(
        h_flex()
            .w_full()
            .px_2p5()
            .py_1p5()
            .gap_2()
            .items_center()
            .justify_between()
            .rounded_lg()
            .bg(c.warning.opacity(0.12))
            .border_1()
            .border_color(c.warning.opacity(0.4))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(c.fg)
                    .child(t("library.media.ffmpeg_missing")),
            )
            .when(st.can_download, |row| {
                row.child(
                    outline_btn(
                        "media-download-ffmpeg",
                        t("library.media.ffmpeg_download"),
                        on_download,
                    )
                    .with_size(Size::XSmall)
                    .with_loading(installing),
                )
            })
            .into_any_element(),
    )
}

pub(crate) struct MediaCardSpec<'a> {
    pub(crate) id_prefix: &'static str,
    pub(crate) kind: MediaKind,
    pub(crate) title: SharedString,
    pub(crate) path: Option<&'a str>,
    pub(crate) origin: MediaOrigin,
    pub(crate) probe: Option<&'a MediaProbe>,
    pub(crate) poster: Option<&'a str>,
    pub(crate) can_clear: bool,
}

pub(crate) type MediaClickFn = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub(crate) struct MusicCapsuleSpec<'a> {
    pub(crate) id_prefix: &'static str,
    pub(crate) path: Option<&'a str>,
    pub(crate) track_count: Option<usize>,
    pub(crate) missing: bool,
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
        let can_play = !missing && !empty_folder;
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
            .on_click(move |_, _, cx| toggle_audition_file(&p_str, aud_label.clone(), cx));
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
    file_name: Option<SharedString>,
    empty_hint: SharedString,
    right_meta: Option<SharedString>,
    cx: &mut App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let thumb = (spec.kind == MediaKind::Video && !missing)
        .then_some(spec.poster)
        .flatten()
        .and_then(|p| {
            irori_ui::components::art_img(p, 320, false, cx).map(|i| {
                i.size_full()
                    .object_fit(ObjectFit::Cover)
                    .into_any_element()
            })
        });
    if let Some(img_el) = thumb {
        div()
            .relative()
            .w_full()
            .h(rems(5.0))
            .rounded_lg()
            .overflow_hidden()
            .bg(c.muted_bg)
            .border_1()
            .border_color(c.hairline)
            .child(img_el)
            .when_some(right_meta, |box_el, d| {
                box_el.child(
                    div()
                        .absolute()
                        .bottom_1()
                        .right_1()
                        .px_1p5()
                        .py(rems(0.08))
                        .rounded_md()
                        .bg(c.bg.opacity(0.82))
                        .text_xs()
                        .text_color(c.fg)
                        .child(d),
                )
            })
            .into_any_element()
    } else {
        h_flex()
            .w_full()
            .h(rems(2.6))
            .px_2p5()
            .gap_2()
            .items_center()
            .justify_between()
            .rounded_lg()
            .bg(c.muted_bg.opacity(0.85))
            .border_1()
            .border_color(c.hairline)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(if file_name.is_some() { c.fg } else { c.muted })
                    .child(file_name.unwrap_or(empty_hint)),
            )
            .when_some(right_meta, |row, d| {
                row.child(div().text_xs().text_color(c.muted).child(d))
            })
            .into_any_element()
    }
}

/// Compact card for `Preview video` or `Theme music` inside `EditGameDialog` / `SideloadDialog`.
pub(crate) fn render_media_card(
    spec: MediaCardSpec<'_>,
    on_browse: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_browse_folder: Option<MediaClickFn>,
    on_clear: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &mut App,
) -> AnyElement {
    let c = UiColors::of(cx);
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
            aud_label,
            playing,
        },
        on_browse,
        on_browse_folder,
        on_clear,
    );
    let body = render_media_card_body(&spec, missing, file_name, empty_hint, right_meta, cx);

    v_flex()
        .flex_1()
        .min_w_0()
        .p_2()
        .gap_2()
        .rounded_xl()
        .bg(if active_path.is_some() && !missing && !empty_folder {
            c.primary.opacity(0.05)
        } else {
            c.secondary.opacity(0.45)
        })
        .border_1()
        .border_color(if missing || empty_folder {
            c.warning.opacity(0.55)
        } else if active_path.is_some() {
            c.primary.opacity(0.45)
        } else {
            c.hairline
        })
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_1()
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .min_w_0()
                        .child(Icon::new(icon).xsmall().text_color(c.muted))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .font_semibold()
                                .text_color(c.fg)
                                .child(spec.title),
                        ),
                )
                .children(badge),
        )
        .child(body)
        .child(footer)
        .into_any_element()
}

/// Compact `Music picker` capsule for collection dialogs and global library music.
/// Returns a `Stateful<Div>` so callers can attach drag-and-drop handlers directly.
pub(crate) fn render_music_capsule(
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
    let c = UiColors::of(cx);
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
    });

    let drop_bg = c.primary.opacity(0.08);
    h_flex()
        .id(id_prefix)
        .w_full()
        .px_2p5()
        .py_1p5()
        .gap_2()
        .items_center()
        .justify_between()
        .rounded_xl()
        .bg(c.secondary.opacity(0.38))
        .border_1()
        .border_color(if missing || empty_folder {
            c.warning.opacity(0.55)
        } else {
            c.hairline
        })
        .drag_over::<ExternalPaths>(move |s, _, _, _| s.border_color(c.primary).bg(drop_bg))
        .keyboard_focusable(cx)
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(icon_halo(IconName::Music, c.primary, rems(1.5), cx))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .font_medium()
                                .text_color(if name.is_some() { c.fg } else { c.muted })
                                .child(name.unwrap_or_else(|| t("library.media.no_track"))),
                        )
                        .when_some(subtitle, |col, sub| {
                            col.child(
                                div()
                                    .text_xs()
                                    .text_color(if missing || empty_folder {
                                        c.warning
                                    } else {
                                        c.muted
                                    })
                                    .child(sub),
                            )
                        }),
                ),
        )
        .child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .children(play_btn)
                .child(
                    outline_btn(
                        SharedString::from(format!("{id_prefix}-file")),
                        t("library.media.file"),
                        on_pick_file,
                    )
                    .with_size(Size::XSmall),
                )
                .child(
                    outline_btn(
                        SharedString::from(format!("{id_prefix}-folder")),
                        t("library.media.folder"),
                        on_pick_folder,
                    )
                    .with_size(Size::XSmall),
                )
                .when(active.is_some(), |row| {
                    row.child(
                        icon_btn(
                            SharedString::from(format!("{id_prefix}-clear")),
                            IconName::Close,
                            t("library.edit.action_clear"),
                            move |e, w, cx| {
                                ambient_media::stop_audition(cx);
                                on_clear(e, w, cx);
                            },
                        )
                        .with_compact(),
                    )
                }),
        )
}

pub(crate) use super::category_music::category_music_button;
