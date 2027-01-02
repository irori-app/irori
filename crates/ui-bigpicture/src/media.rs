//! Unified Big Picture media source resolution and transport dispatch shared by
//! the top bar, Quick Access drawer, in-game overlay drawer, and media volume
//! picker.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Hsla, Img, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_services::now_playing::MediaPlayerInfo;
use irori_ui::ambient_media::{self, MusicPillInfo, MusicSourceKind};
use irori_ui::components::RowClickFn;
use irori_ui::i18n::t;
use irori_ui::models;

use crate::colors::Colors;
use crate::row_helpers::{bp_art_box, bp_h_box, bp_step_media_volume_wheel};

#[derive(Clone, Copy)]
pub enum MediaCmd {
    PlayPause,
    Next,
    Prev,
    StepVol(i32),
    LaunchYtm,
}

pub enum BpMediaSource {
    External(MediaPlayerInfo),
    Ambient(MusicPillInfo),
}

pub fn spawn_media_cmd(cmd: MediaCmd, cx: &App) {
    let b = irori_ui::backend(cx);
    irori_ui::run(cx, async move {
        match cmd {
            MediaCmd::PlayPause => b.hw.now_playing_play_pause().await,
            MediaCmd::Next => b.hw.now_playing_next().await,
            MediaCmd::Prev => b.hw.now_playing_previous().await,
            MediaCmd::StepVol(delta) => b.hw.now_playing_step_volume(delta).await,
            MediaCmd::LaunchYtm => b.hw.launch_ytm_rs().await,
        }
    })
    .detach();
}

pub fn active_media_player(cx: &App) -> Option<MediaPlayerInfo> {
    models(cx)
        .now_playing
        .read(cx)
        .state
        .active_player()
        .cloned()
}

/// Resolve the single active media source shown in Big Picture's top bar and
/// Quick Access Audio card: active external playback wins; otherwise Irori's
/// ambient music takes over unless the user explicitly switched back to a
/// paused external player.
pub fn active_bp_media(cx: &App) -> Option<BpMediaSource> {
    let external = active_media_player(cx);
    let external_playing = external.as_ref().is_some_and(|p| p.playing);
    let ambient = ambient_media::try_controller(cx).and_then(|c| c.read(cx).now_playing_pill());
    let prefer_ext = ambient_media::prefers_external(cx);
    if external_playing {
        external.map(BpMediaSource::External)
    } else if let Some(info) = ambient {
        if prefer_ext && let Some(p) = external {
            Some(BpMediaSource::External(p))
        } else {
            Some(BpMediaSource::Ambient(info))
        }
    } else {
        external.map(BpMediaSource::External)
    }
}

/// Current volume percentage (`0..=100`) of the active Big Picture media source.
pub fn active_bp_media_volume(cx: &App) -> u32 {
    match active_bp_media(cx) {
        Some(BpMediaSource::Ambient(_)) => models(cx)
            .settings
            .read(cx)
            .app
            .ambient_media
            .music_volume
            .min(100),
        Some(BpMediaSource::External(p)) => p.volume_percent.unwrap_or(100).min(100),
        None => 100,
    }
}

/// Adjust volume of whichever media source is currently shown in Big Picture.
pub fn step_bp_media_volume(delta: i32, cx: &mut App) {
    match active_bp_media(cx) {
        Some(BpMediaSource::Ambient(_)) => {
            ambient_media::step_music_volume(delta, cx);
        }
        Some(BpMediaSource::External(_)) => spawn_media_cmd(MediaCmd::StepVol(delta), cx),
        None => {}
    }
}

/// Whether `Switch player` should appear in Quick Access -> Audio.
pub fn can_switch_bp_media(cx: &App) -> bool {
    let state = &models(cx).now_playing.read(cx).state;
    let ext_count = state.players.len();
    let ext_playing = state.active_player().is_some_and(|p| p.playing);
    let has_ambient = ambient_media::try_controller(cx)
        .and_then(|c| c.read(cx).now_playing_pill())
        .is_some();
    ext_count > 1 || (has_ambient && ext_count >= 1 && !ext_playing)
}

/// Cycle between Irori ambient music and paused external players (or between
/// multiple external players when an external player is actively playing).
pub fn cycle_bp_media_player(cx: &mut App) {
    let external = active_media_player(cx);
    let ext_playing = external.as_ref().is_some_and(|p| p.playing);
    let has_ambient = ambient_media::try_controller(cx)
        .and_then(|c| c.read(cx).now_playing_pill())
        .is_some();
    if !ext_playing && has_ambient && external.is_some() {
        let prefer = ambient_media::prefers_external(cx);
        ambient_media::set_prefers_external(!prefer, cx);
        return;
    }
    irori_ui::backend(cx).hw.now_playing_cycle_player();
}

/// Dispatch a transport command (`PlayPause`, `Next`, `Prev`, `StepVol`) to
/// whichever source (`Ambient` or `External`) is currently shown.
pub fn dispatch_bp_media_cmd(cmd: MediaCmd, cx: &mut App) {
    if matches!(cmd, MediaCmd::LaunchYtm) {
        spawn_media_cmd(cmd, cx);
        return;
    }
    match active_bp_media(cx) {
        Some(BpMediaSource::Ambient(info)) => match cmd {
            MediaCmd::PlayPause => ambient_media::toggle_mute(cx),
            MediaCmd::Next if info.can_skip && !info.muted => ambient_media::next_track(cx),
            MediaCmd::Prev if info.can_skip && !info.muted => ambient_media::prev_track(cx),
            MediaCmd::StepVol(delta) => {
                ambient_media::step_music_volume(delta, cx);
            }
            _ => {}
        },
        Some(BpMediaSource::External(_)) => spawn_media_cmd(cmd, cx),
        None => {}
    }
}

pub fn player_title(p: &MediaPlayerInfo) -> String {
    if p.title.is_empty() {
        p.identity.clone()
    } else {
        p.title.clone()
    }
}

pub fn ambient_art_img(info: &MusicPillInfo, size_px: u32, cx: &mut App) -> Option<Img> {
    let MusicSourceKind::Theme(id) = &info.kind else {
        return None;
    };
    let url = {
        let lib = models(cx).library.read(cx);
        lib.snapshot.get(id).and_then(|g| {
            g.art_square
                .as_deref()
                .or(g.art_cover.as_deref())
                .or(g.art_icon.as_deref())
                .map(str::to_string)
        })
    }?;
    irori_ui::components::art_img(&url, size_px, false, cx)
}

pub fn ambient_subtitle(kind: &MusicSourceKind) -> SharedString {
    t(match kind {
        MusicSourceKind::Theme(_) => "bigpicture.media.theme_music",
        MusicSourceKind::Collection => "bigpicture.media.collection_music",
        MusicSourceKind::Global | MusicSourceKind::PackAmbient => "bigpicture.media.library_music",
    })
}

/// Name of what plays, as the top-bar pill shows it.
pub fn top_media_label(cx: &App) -> Option<SharedString> {
    Some(match active_bp_media(cx)? {
        BpMediaSource::External(player) => player_title(&player).into(),
        BpMediaSource::Ambient(info) => info.label.to_string().into(),
    })
}

/// Unified compact top-bar media pill (`show_label` off leaves the art and
/// the button): clicking the body invokes `on_open_audio`;
/// clicking the Play/Pause icon toggles playback directly; scrolling adjusts
/// volume for the active source.
pub fn render_top_media_pill(
    c: Colors,
    capsule_bg: Hsla,
    capsule_border: Hsla,
    show_label: bool,
    on_open_audio: RowClickFn,
    cx: &mut App,
) -> Option<AnyElement> {
    let source = active_bp_media(cx)?;
    let (label, playing, art) = match &source {
        BpMediaSource::External(player) => (
            player_title(player),
            player.playing,
            models::now_playing_art_img(64, cx),
        ),
        BpMediaSource::Ambient(info) => (
            info.label.to_string(),
            !info.muted,
            ambient_art_img(info, 64, cx),
        ),
    };
    let (play_ic, play_col, bd) = if playing {
        (IconName::Pause, c.primary, c.primary.opacity(0.5))
    } else {
        (IconName::Play, c.muted_foreground, capsule_border)
    };
    Some(
        bp_h_box(999.0, capsule_bg, bd)
            .id("bp-top-media")
            .role(Role::Button)
            .aria_label(label.clone())
            .w_auto()
            .flex_shrink_0()
            .h(rems(crate::top_bar::ITEM_H))
            .max_w(rems(crate::top_bar::MEDIA_MAX))
            .pl_1()
            .pr_1p5()
            .gap_1p5()
            .cursor_pointer()
            .text_sm()
            .text_color(if playing {
                c.foreground
            } else {
                c.muted_foreground
            })
            .hover(|s| s.bg(c.foreground.opacity(0.10)))
            .child(
                bp_art_box(
                    art,
                    IconName::Music,
                    if playing { c.primary } else { c.foreground },
                    c.primary.opacity(0.16),
                    rems(999.0),
                )
                .size(rems(1.6)),
            )
            .when(show_label, |d| {
                d.child(div().min_w_0().truncate().child(label))
            })
            .child(
                h_flex()
                    .id("bp-top-media-toggle")
                    .size(rems(1.5))
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .hover(|s| s.bg(c.foreground.opacity(0.14)))
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                        dispatch_bp_media_cmd(MediaCmd::PlayPause, cx);
                    })
                    .child(Icon::new(play_ic).xsmall().text_color(play_col)),
            )
            .on_scroll_wheel(bp_step_media_volume_wheel)
            .on_click(move |ev, window, cx| on_open_audio(ev, window, cx))
            .into_any_element(),
    )
}
