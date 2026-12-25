//! `LookTab::Media` body for Irori's Display studio popover (visible in Grid,
//! List, and Focus). Controls desktop/global music scope, collection music,
//! theme music, music volume, and optional library-wide background music.

use gpui_kit::assets::IconName;
use gpui_kit::component::slider::{Slider, SliderState};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    div, rems,
};
use irori_core::settings::{AmbientMediaPrefs, AmbientMediaScope};
use irori_services::CategoryRef;
use irori_ui::UiColors;
use irori_ui::components::Pill;
use irori_ui::i18n::t;
use irori_ui::{backend, models};

use super::controls::labeled_bar;
use super::sections::switch_row;
use super::{Segment, control_label, surface_card};
use crate::dialogs::media_picker::{
    MediaKind, MusicCapsuleSpec, persist_ambient, pick_media_file, pick_music_folder, remember_dir,
    render_music_capsule,
};

fn persist_category_music(cat: CategoryRef, val: Option<String>, cx: &App) {
    let mut look = models(cx).library.read(cx).user.category_look(&cat);
    look.music = val;
    let (b, w) = (backend(cx), backend(cx));
    irori_ui::state::run_infallible(cx, async move {
        if let Err(err) = b
            .spawn_blocking(move || w.userdata.set_category_look(&cat, look))
            .await
        {
            tracing::warn!(%err, "failed to save collection music");
        }
    })
    .detach();
}

fn build_global_music_picker(prefs: &AmbientMediaPrefs, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    v_flex()
        .w_full()
        .gap_1p5()
        .child(control_label(t("library.media.library_music"), cx))
        .child(
            render_music_capsule(
                MusicCapsuleSpec {
                    id_prefix: "look-global-music",
                    path: prefs.global_music_path(),
                    track_count: None,
                    missing: false,
                },
                |_, _, cx| {
                    let fut = pick_media_file(MediaKind::Audio, t("library.media.pick_audio"), cx);
                    cx.spawn(async move |cx| {
                        if let Some(path) = fut.await {
                            cx.update(|cx| {
                                remember_dir(MediaKind::Audio, &path, false, cx);
                                let s = path.to_string_lossy().into_owned();
                                persist_ambient(cx, move |p| p.global_music = Some(s));
                            });
                        }
                    })
                    .detach();
                },
                |_, _, cx| {
                    let fut = pick_music_folder(t("library.media.pick_folder"), cx);
                    cx.spawn(async move |cx| {
                        if let Some(path) = fut.await {
                            cx.update(|cx| {
                                remember_dir(MediaKind::Audio, &path, true, cx);
                                let s = path.to_string_lossy().into_owned();
                                persist_ambient(cx, move |p| p.global_music = Some(s));
                            });
                        }
                    })
                    .detach();
                },
                |_, _, cx| persist_ambient(cx, |p| p.global_music = None),
                cx,
            )
            .on_drop(|paths: &gpui_kit::ExternalPaths, _, cx| {
                if let Some((p, is_dir)) =
                    crate::dialogs::media_picker::first_music_drop(paths.paths())
                {
                    remember_dir(MediaKind::Audio, &p, is_dir, cx);
                    let s = p.to_string_lossy().into_owned();
                    persist_ambient(cx, move |prefs| prefs.global_music = Some(s));
                }
            }),
        )
        .child(
            div()
                .pt(rems(0.2))
                .text_xs()
                .text_color(c.muted)
                .child(t("library.media.desktop_video_note")),
        )
        .into_any_element()
}

fn build_collection_music_picker(cat: CategoryRef, col_name: String, cx: &App) -> AnyElement {
    let cur = models(cx).library.read(cx).user.category_look(&cat).music;
    let (c1, c2, c3, c4) = (cat.clone(), cat.clone(), cat.clone(), cat);
    v_flex()
        .w_full()
        .gap_1p5()
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .child(control_label(t("library.media.collection_music"), cx))
                .child(Pill::neutral(col_name.into())),
        )
        .child(
            render_music_capsule(
                MusicCapsuleSpec {
                    id_prefix: "look-collection-music",
                    path: cur.as_deref(),
                    track_count: None,
                    missing: false,
                },
                move |_, _, cx| {
                    let cat = c1.clone();
                    let fut = pick_media_file(MediaKind::Audio, t("library.media.pick_audio"), cx);
                    cx.spawn(async move |cx| {
                        if let Some(path) = fut.await {
                            cx.update(|cx| {
                                remember_dir(MediaKind::Audio, &path, false, cx);
                                persist_category_music(
                                    cat,
                                    Some(path.to_string_lossy().into_owned()),
                                    cx,
                                );
                            });
                        }
                    })
                    .detach();
                },
                move |_, _, cx| {
                    let cat = c2.clone();
                    let fut = pick_music_folder(t("library.media.pick_folder"), cx);
                    cx.spawn(async move |cx| {
                        if let Some(path) = fut.await {
                            cx.update(|cx| {
                                remember_dir(MediaKind::Audio, &path, true, cx);
                                persist_category_music(
                                    cat,
                                    Some(path.to_string_lossy().into_owned()),
                                    cx,
                                );
                            });
                        }
                    })
                    .detach();
                },
                move |_, _, cx| persist_category_music(c3.clone(), None, cx),
                cx,
            )
            .on_drop(move |paths: &gpui_kit::ExternalPaths, _, cx| {
                if let Some((p, is_dir)) =
                    crate::dialogs::media_picker::first_music_drop(paths.paths())
                {
                    remember_dir(MediaKind::Audio, &p, is_dir, cx);
                    persist_category_music(c4.clone(), Some(p.to_string_lossy().into_owned()), cx);
                }
            }),
        )
        .into_any_element()
}

/// Build the sections of the `Media` tab inside the Display popover.
fn active_music_player(cx: &mut App) -> Option<AnyElement> {
    use gpui_kit::component::button::{Button, ButtonVariants as _};
    use irori_ui::ambient_media::{self, MusicSourceKind};
    let track = ambient_media::try_controller(cx)?
        .read(cx)
        .now_playing_pill()?;
    let cover = match &track.kind {
        MusicSourceKind::Theme(id) => models(cx).library.read(cx).snapshot.get(id).and_then(|g| {
            g.art_square
                .clone()
                .or_else(|| g.art_cover.clone())
                .or_else(|| g.art_icon.clone())
        }),
        _ => None,
    };
    let art = cover
        .as_deref()
        .and_then(|url| irori_ui::components::art_img(url, 80, false, cx));
    let mut line = h_flex()
        .gap_2()
        .items_center()
        .w_full()
        .p_2()
        .rounded_lg()
        .bg(UiColors::of(cx).secondary);
    if let Some(img) = art {
        line = line.child(img.size(rems(2.)).rounded_md());
    } else {
        line = line.child(Icon::new(IconName::Music));
    }
    line = line.child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_sm()
            .child(track.label),
    );
    if !track.muted && !irori_ui::style::reduce_motion(cx) {
        use gpui_kit::{Animation, AnimationExt as _};
        let mut waves = h_flex().h(rems(1.)).items_center().gap(rems(0.1));
        for (index, duration) in [610, 430, 540].into_iter().enumerate() {
            waves = waves.child(
                div()
                    .w(rems(0.14))
                    .rounded_full()
                    .bg(UiColors::of(cx).primary)
                    .with_animation(
                        ("library-playing", index),
                        Animation::new(std::time::Duration::from_millis(duration)).repeat(),
                        |bar, t| bar.h(rems(0.25 + 0.65 * (t * std::f32::consts::PI).sin())),
                    ),
            );
        }
        line = line.child(waves);
    }
    if track.can_skip {
        line = line.child(
            Button::new("media-prev")
                .small()
                .ghost()
                .rounded_full()
                .icon(IconName::SkipBack)
                .on_click(|_, _, cx| ambient_media::prev_track(cx)),
        );
    }
    line = line.child(
        Button::new("media-play")
            .small()
            .ghost()
            .rounded_full()
            .icon(if track.muted {
                IconName::Play
            } else {
                IconName::Pause
            })
            .on_click(|_, _, cx| ambient_media::toggle_mute(cx)),
    );
    if track.can_skip {
        line = line.child(
            Button::new("media-next")
                .small()
                .ghost()
                .rounded_full()
                .icon(IconName::SkipForward)
                .on_click(|_, _, cx| ambient_media::next_track(cx)),
        );
    }
    Some(line.into_any_element())
}

pub(super) fn build_media_tab(
    prefs: &AmbientMediaPrefs,
    music_slider: &Entity<SliderState>,
    active_collection: Option<(CategoryRef, String)>,
    cx: &mut App,
) -> Vec<AnyElement> {
    let c = UiColors::of(cx);
    let scopes = [
        (
            AmbientMediaScope::Off,
            "look-media-off",
            "library.media.scope.off",
        ),
        (
            AmbientMediaScope::BigPictureOnly,
            "look-media-bp",
            "library.media.scope.big_picture",
        ),
        (
            AmbientMediaScope::DesktopOnly,
            "look-media-desktop",
            "library.media.scope.desktop",
        ),
        (
            AmbientMediaScope::Both,
            "look-media-both",
            "library.media.scope.both",
        ),
    ]
    .into_iter()
    .map(|(scope, id, key)| {
        Segment::new(id, t(key), prefs.scope == scope, move |cx| {
            persist_ambient(cx, move |p| p.scope = scope);
        })
    });

    let toggles = surface_card(
        [
            switch_row(
                "look-media-collection",
                IconName::Music,
                cx.theme().chart_2,
                t("library.media.collection_music"),
                prefs.collection_music,
                |on, cx| persist_ambient(cx, move |p| p.collection_music = on),
                cx,
            ),
            switch_row(
                "look-media-theme",
                IconName::Music,
                c.primary,
                t("library.media.theme_music"),
                prefs.theme_music,
                |on, cx| persist_ambient(cx, move |p| p.theme_music = on),
                cx,
            ),
        ],
        cx,
    );

    let volume_row = surface_card(
        [v_flex()
            .debug_selector(|| "look-section-music-volume".into())
            .gap_1()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(control_label(t("library.media.music_volume"), cx))
                    .child(Pill::neutral(format!("{}%", prefs.music_volume).into()).mono()),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_1()
                    .child(
                        Icon::new(if prefs.music_volume == 0 {
                            IconName::VolumeX
                        } else {
                            IconName::Volume2
                        })
                        .xsmall()
                        .text_color(c.muted),
                    )
                    .child(
                        div().flex_1().min_w_0().px_2p5().py_0p5().child(
                            Slider::new(music_slider)
                                .accessibility_label(t("library.media.music_volume"))
                                .w_full(),
                        ),
                    )
                    .child(Icon::new(IconName::Volume2).xsmall().text_color(c.muted)),
            )
            .into_any_element()],
        cx,
    );

    let scope_bar = labeled_bar(
        Some("look-section-media-scope"),
        control_label(t("library.media.scope_label"), cx),
        scopes,
        cx,
    );
    if prefs.scope == AmbientMediaScope::Off {
        return vec![scope_bar];
    }

    let mut sections = vec![scope_bar, toggles, volume_row];
    if let Some(player) = active_music_player(cx) {
        sections.insert(1, player);
    }
    if let Some((cat, col_name)) = active_collection {
        sections.push(build_collection_music_picker(cat, col_name, cx));
    }
    sections.push(build_global_music_picker(prefs, cx));
    sections
}
