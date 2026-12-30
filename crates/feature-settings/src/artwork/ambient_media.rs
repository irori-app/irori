//! Per-game `Previews & music` row inside `Game Settings -> Media`:
//! `Preview video` and `Theme music` Bento cards with drag-and-drop (files and
//! audio folders), video poster thumbnails, duration/track counts, inline
//! `Play` / `Stop` audition, optional `ffmpeg` hint, and 1-click
//! `Download media` via ScreenScraper.

use std::path::Path;

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, ExternalPaths, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, PathPromptOptions, Rems, SharedString, StatefulInteractiveElement as _,
    Styled as _, StyledImage as _, Window, black, div, rems, white,
};
use irori_core::GameOverrides;
use irori_ui::ambient_media::{self, display_name};
use irori_ui::backend;
use irori_ui::components::{ArtImage, TrackSelectLabels, art_image, physical_width, track_select};
use irori_ui::i18n::t;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::theme::UiColors;

use crate::widgets::{CAPSULE_RADIUS, group_panel, neutral_pill_tag, semantic_pill_tag};

use super::ArtworkPanel;
use super::media_io::{
    MediaKind, audition_label, format_duration, remember_dir, start_dir, track_count_label,
};
use super::render::{ROW2_WELL_H, compact_art_btn};

impl ArtworkPanel {
    fn choose_media_file(&mut self, kind: MediaKind, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = t(match kind {
            MediaKind::Video => "settings.art.media.pick_video",
            MediaKind::Audio => "settings.art.media.pick_audio",
        });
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
        cx.spawn_in(window, async move |this, cx| {
            let picked = match rx.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Err(e)) => {
                    this.update_in(cx, |_, window, cx| {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.error.file_picker")),
                            cx,
                        );
                    })
                    .ok();
                    None
                }
                _ => None,
            };
            let Some(path) = picked else { return };
            this.update_in(cx, |this, window, cx| {
                if kind.matches(&path) {
                    remember_dir(kind, &path, false, cx);
                    this.set_media(kind, Some(path.to_string_lossy().into_owned()), cx);
                } else {
                    window.push_notification(
                        Notification::error(t("settings.art.media.unsupported_format"))
                            .title(t("settings.art.choose_failed")),
                        cx,
                    );
                }
            })
            .ok();
        })
        .detach();
    }

    fn choose_media_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = start_dir(MediaKind::Audio, cx);
        let rx = cx.prompt_for_paths_in_dir(
            PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: Some(t("settings.art.media.pick_folder")),
            },
            dir,
        );
        cx.spawn_in(window, async move |this, cx| {
            let picked = match rx.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Err(e)) => {
                    this.update_in(cx, |_, window, cx| {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.error.file_picker")),
                            cx,
                        );
                    })
                    .ok();
                    None
                }
                _ => None,
            };
            let Some(path) = picked else { return };
            this.update_in(cx, |this, _, cx| {
                remember_dir(MediaKind::Audio, &path, true, cx);
                this.set_media(
                    MediaKind::Audio,
                    Some(path.to_string_lossy().into_owned()),
                    cx,
                );
            })
            .ok();
        })
        .detach();
    }

    fn download_ffmpeg(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.media.installing_ffmpeg {
            return;
        }
        self.media.installing_ffmpeg = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let offer = b.metadata.ffmpeg_download_offer().await?;
            b.metadata.download_ffmpeg(&offer).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            this.update_in(cx, |this, window, cx| {
                this.media.installing_ffmpeg = false;
                if let Err(e) = res {
                    window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("settings.art.media.ffmpeg_download")),
                        cx,
                    );
                } else {
                    let b = backend(cx);
                    let st_task = irori_ui::state::run_infallible(cx, async move {
                        b.metadata.ffmpeg_status(true).await
                    });
                    cx.spawn_in(window, async move |this, cx| {
                        if let Some(st) = st_task.await {
                            this.update_in(cx, |this, _, cx| {
                                this.media.ffmpeg = Some(st);
                                cx.notify();
                            })
                            .ok();
                        }
                    })
                    .detach();
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn render_media_row(
        &self,
        overrides: &GameOverrides,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let download_btn = Button::new("art-media-download")
            .outline()
            .small()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::Download)
            .label(t("settings.art.media.download"))
            .tooltip(t("settings.art.media.download_tip"))
            .on_click(cx.listener(|this, _, window, cx| {
                irori_ui::hooks::download_media_for_game(this.id.clone(), window, cx);
            }));
        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .flex_wrap()
            .pt_1()
            .child(
                h_flex()
                    .gap_2()
                    .font_semibold()
                    .child(Icon::new(IconName::Music).small())
                    .child(t("settings.art.studio.music")),
            )
            .child(download_btn);

        let ffmpeg_hint = self.media.ffmpeg.filter(|st| !st.found).map(|st| {
            h_flex()
                .w_full()
                .px_3()
                .py_2()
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
                        .child(t("settings.art.media.ffmpeg_missing")),
                )
                .when(st.can_download, |row| {
                    row.child(
                        Button::new("art-media-download-ffmpeg")
                            .outline()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .label(t("settings.art.media.ffmpeg_download"))
                            .loading(self.media.installing_ffmpeg)
                            .disabled(self.media.installing_ffmpeg)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.download_ffmpeg(window, cx)),
                            ),
                    )
                })
        });

        let video_card = self.render_media_card(MediaKind::Video, overrides, window, cx);
        let audio_card = self.render_media_card(MediaKind::Audio, overrides, window, cx);

        v_flex()
            .w_full()
            .gap_2p5()
            .child(header)
            .children(ffmpeg_hint)
            .child(video_card)
            .child(audio_card)
            .into_any_element()
    }

    fn render_media_card(
        &self,
        kind: MediaKind,
        overrides: &GameOverrides,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = kind.id();
        let id = |part: &str| ElementId::Name(format!("art-media-{part}-{name}").into());
        let custom_path = match kind {
            MediaKind::Video => overrides.preview_video.as_deref(),
            MediaKind::Audio => overrides.preview_audio.as_deref(),
        }
        .map(str::trim)
        .filter(|s| !s.is_empty());
        let ss_path = if kind == MediaKind::Video && custom_path.is_none() {
            self.media.ss_video.as_deref()
        } else {
            None
        };
        let active_path = custom_path.or(ss_path);
        let probe = match kind {
            MediaKind::Video => &self.media.video,
            MediaKind::Audio => &self.media.audio,
        };
        let probe_info = (active_path.is_some_and(|p| p == probe.path))
            .then_some(probe.info.as_ref())
            .flatten();
        let poster = (kind == MediaKind::Video && active_path.is_some_and(|p| p == probe.path))
            .then_some(probe.poster.as_deref())
            .flatten();
        let missing = active_path.is_some() && probe_info.is_some_and(|p| !p.exists);
        let is_dir = active_path.is_some() && probe_info.is_some_and(|p| p.is_dir);
        let empty_folder = is_dir && probe_info.is_some_and(|p| p.track_count == 0);
        let subtitle: Option<SharedString> = if is_dir {
            probe_info.map(|p| track_count_label(p.track_count))
        } else {
            probe_info
                .and_then(|p| p.duration)
                .map(|d| SharedString::from(format_duration(d)))
        };

        let key = self.id.key();
        let lbl = audition_label(kind, &key);
        let playing = ambient_media::controller(cx)
            .read(cx)
            .audition_label()
            .is_some_and(|l| l == &lbl);

        let c = UiColors::of(cx);
        let th = cx.theme();
        let (drop_target, primary) = (th.drop_target, th.primary);

        let badge = if missing {
            Some((
                id("badge-missing"),
                t("settings.art.media.missing_tip"),
                semantic_pill_tag(t("settings.art.media.missing"), c.warning, cx),
            ))
        } else if empty_folder {
            Some((
                id("badge-empty"),
                t("settings.art.media.empty_folder"),
                semantic_pill_tag(t("settings.art.media.empty_folder"), c.warning, cx),
            ))
        } else if let Some(p) = custom_path {
            let tag = if is_dir {
                t("settings.art.media.folder")
            } else {
                t("settings.art.badge.file")
            };
            Some((
                id("badge-file"),
                SharedString::from(p.to_string()),
                semantic_pill_tag(tag, c.info, cx),
            ))
        } else if ss_path.is_some() {
            Some((
                id("badge-ss"),
                t("settings.field.panel_screenscraper.label"),
                neutral_pill_tag(t("settings.field.panel_screenscraper.label"), cx),
            ))
        } else {
            None
        };

        let title = t(match kind {
            MediaKind::Video => "settings.art.media.preview_video",
            MediaKind::Audio => "settings.art.media.theme_music",
        });
        let icon = match kind {
            MediaKind::Video => IconName::Video,
            MediaKind::Audio => IconName::Music,
        };
        let clear_label = t("settings.art.media.clear");

        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .min_h(rems(1.5))
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .min_w_0()
                    .child(Icon::new(icon).small().text_color(c.muted))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_medium()
                            .text_color(c.fg)
                            .child(title),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .flex_shrink_0()
                    .when_some(badge, |row, (bid, tip, pill)| {
                        row.child(
                            div()
                                .id(bid)
                                .tooltip(move |window, cx| {
                                    irori_ui::tooltip::plain(tip.clone(), window, cx)
                                })
                                .child(pill),
                        )
                    })
                    .when(custom_path.is_some(), |row| {
                        row.child(
                            Button::new(id("reset"))
                                .ghost()
                                .xsmall()
                                .compact()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::Close)
                                .tooltip(clear_label.clone())
                                .accessibility_label(clear_label)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.set_media(kind, None, cx);
                                })),
                        )
                    }),
            );

        let main_track = (kind == MediaKind::Audio)
            .then_some(overrides.preview_audio_main_track.as_deref())
            .flatten();
        let state = MediaCardState {
            kind,
            active_path,
            poster,
            subtitle,
            missing,
            empty_folder,
            lbl,
            playing,
            main_track,
        };
        let well = self.render_media_card_well(&state, window, cx);
        let actions = self.render_media_card_actions(&state, cx);
        let main_track_picker =
            self.render_main_track_picker(kind, is_dir, &probe.tracks, main_track, cx);

        group_panel(cx)
            .id(id("card"))
            .debug_selector(move || format!("art-media-card-{name}"))
            .p_3p5()
            .gap_3()
            .when(missing || empty_folder, |card| {
                card.border_color(c.warning.opacity(0.55))
            })
            .when(!missing && !empty_folder && custom_path.is_some(), |card| {
                card.border_color(c.info.opacity(0.45))
            })
            .drag_over::<ExternalPaths>(move |style, _, _, _| {
                style.bg(drop_target).border_color(primary.opacity(0.65))
            })
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.handle_media_drop(paths.paths(), window, cx);
            }))
            .child(header)
            .child(well)
            .children(main_track_picker)
            .child(actions)
            .into_any_element()
    }

    fn render_main_track_picker(
        &self,
        kind: MediaKind,
        is_dir: bool,
        tracks: &[String],
        main_track: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if kind != MediaKind::Audio || !is_dir || tracks.len() < 2 {
            return None;
        }
        let entity = cx.entity().clone();
        Some(track_select(
            "settings-theme-audio",
            tracks,
            main_track,
            TrackSelectLabels {
                title: t("settings.art.media.main_track"),
                none_shuffle: t("settings.art.media.main_track_none"),
            },
            std::rc::Rc::new(move |next, _, cx| {
                entity.update(cx, |this, cx| this.set_main_track(next, cx));
            }),
            cx,
        ))
    }

    fn render_media_card_well(
        &self,
        s: &MediaCardState<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let th = cx.theme();
        let (radius, ring) = (th.radius, th.ring);
        let kind = s.kind;
        let icon = match kind {
            MediaKind::Video => IconName::Video,
            MediaKind::Audio => IconName::Music,
        };
        let live_frame = (kind == MediaKind::Video && s.playing)
            .then(|| {
                ambient_media::try_controller(cx)?
                    .read(cx)
                    .audition_frame(&s.lbl)
            })
            .flatten()
            .map(|f| {
                gpui_kit::img(f)
                    .size_full()
                    .object_fit(ObjectFit::Contain)
                    .into_any_element()
            });
        let poster_img = live_frame.or_else(|| {
            (!s.missing).then_some(s.poster).flatten().and_then(|u| {
                match art_image(u, physical_width(Rems(22.0), window), false, cx) {
                    ArtImage::Ready(img) => Some(
                        img.size_full()
                            .object_fit(ObjectFit::Cover)
                            .into_any_element(),
                    ),
                    _ => None,
                }
            })
        });
        let drop_hint = t(match kind {
            MediaKind::Video => "settings.art.media.drop_video_hint",
            MediaKind::Audio => "settings.art.media.drop_audio_hint",
        });
        let well_inner: AnyElement = if let Some(img) = poster_img {
            div()
                .relative()
                .size_full()
                .child(img)
                .when_some(s.subtitle.clone(), |el, d| {
                    el.child(
                        div()
                            .absolute()
                            .bottom_2()
                            .right_2()
                            .px_1p5()
                            .py_0p5()
                            .rounded_md()
                            .bg(black().opacity(0.72))
                            .text_xs()
                            .font_medium()
                            .text_color(white())
                            .child(d),
                    )
                })
                .into_any_element()
        } else if let Some(p) = s.active_path {
            let fname = display_name(Path::new(p));
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_1p5()
                .px_4()
                .child(
                    Icon::new(icon)
                        .size_5()
                        .text_color(if s.missing || s.empty_folder {
                            c.warning
                        } else {
                            c.muted
                        }),
                )
                .child(
                    div()
                        .max_w_full()
                        .truncate()
                        .text_xs()
                        .font_medium()
                        .text_color(c.fg)
                        .child(fname),
                )
                .when_some(s.subtitle.clone(), |el, d| {
                    el.child(div().text_xs().text_color(c.muted).child(d))
                })
                .into_any_element()
        } else {
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_1p5()
                .px_4()
                .text_color(c.muted)
                .child(Icon::new(icon))
                .child(div().text_xs().text_color(c.muted).child(drop_hint))
                .into_any_element()
        };
        let well_tip = t("settings.art.choose_file");
        let id = ElementId::Name(format!("art-media-well-{}", kind.id()).into());
        div()
            .id(id)
            .relative()
            .w_full()
            .h(rems(if s.active_path.is_none() {
                4.0
            } else {
                ROW2_WELL_H
            }))
            .overflow_hidden()
            .rounded(radius)
            .bg(c.muted_bg)
            .border_1()
            .border_color(c.hairline)
            .cursor_pointer()
            .hover(move |st| st.border_color(ring))
            .focus(move |st| st.border_color(ring))
            .keyboard_focusable(cx)
            .tooltip(move |window, cx| irori_ui::tooltip::plain(well_tip.clone(), window, cx))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.choose_media_file(kind, window, cx);
            }))
            .child(well_inner)
            .into_any_element()
    }

    fn render_media_card_actions(
        &self,
        s: &MediaCardState<'_>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = s.kind;
        let name = kind.id();
        let id = |part: &str| ElementId::Name(format!("art-media-{part}-{name}").into());
        if let Some(p) = s.active_path {
            let can_play = !s.missing && !s.empty_folder;
            let play_path = p.to_string();
            let main_track = s.main_track.map(str::to_owned);
            let lbl = s.lbl.clone();
            h_flex()
                .items_center()
                .gap_1p5()
                .child(
                    Button::new(id("play"))
                        .outline()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .icon(if s.playing {
                            IconName::Square
                        } else {
                            IconName::Play
                        })
                        .label(t(if s.playing {
                            "settings.art.media.stop"
                        } else {
                            "settings.art.media.play"
                        }))
                        .disabled(!can_play)
                        .on_click(move |_, _, cx| {
                            irori_ui::media_picker::toggle_audition_file_with_track(
                                &play_path,
                                main_track.clone(),
                                lbl.clone(),
                                cx,
                            )
                        }),
                )
                .child(
                    compact_art_btn(id("file"), IconName::File, "settings.art.choose_file")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.choose_media_file(kind, window, cx);
                        })),
                )
                .when(kind == MediaKind::Audio, |row| {
                    row.child(
                        compact_art_btn(
                            id("folder"),
                            IconName::FolderOpen,
                            "settings.art.media.pick_folder",
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.choose_media_folder(window, cx);
                        })),
                    )
                })
                .into_any_element()
        } else {
            h_flex()
                .items_center()
                .gap_1p5()
                .child(
                    Button::new(id("file"))
                        .outline()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::File)
                        .label(t("settings.art.badge.file"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.choose_media_file(kind, window, cx);
                        })),
                )
                .when(kind == MediaKind::Audio, |row| {
                    row.child(
                        Button::new(id("folder"))
                            .outline()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::FolderOpen)
                            .label(t("settings.art.media.folder"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.choose_media_folder(window, cx);
                            })),
                    )
                })
                .into_any_element()
        }
    }
}

struct MediaCardState<'a> {
    kind: MediaKind,
    active_path: Option<&'a str>,
    poster: Option<&'a str>,
    subtitle: Option<SharedString>,
    missing: bool,
    empty_folder: bool,
    lbl: SharedString,
    playing: bool,
    main_track: Option<&'a str>,
}
