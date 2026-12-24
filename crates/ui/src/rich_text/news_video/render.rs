//! GPUI rendering (inline player card, status overlays, controls bar, and
//! theater lightbox) for [`NewsVideoPlayer`].

use std::time::Instant;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnchoredPositionMode, AnyElement, App, Context, InteractiveElement as _, IntoElement,
    KeyDownEvent, ObjectFit, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, anchored, canvas,
    deferred, div, img, rems,
};

use super::{
    NEWS_VIDEO_THUMB_PX, NewsVideoPlayer, NewsVideoSource, PlayerState, THEATER_MAX_W_REM,
    VIDEO_CARD_H_REM, VIDEO_CARD_MAX_W_REM,
};
use crate::components::{ArtImage, art_image};
use crate::i18n::t;
use crate::state::backend;

impl NewsVideoPlayer {
    fn render_still(&self, cx: &mut App) -> Option<AnyElement> {
        let img_el = match &self.source {
            NewsVideoSource::Direct { poster_url, .. } => poster_url.as_deref().and_then(|u| {
                match art_image(u, NEWS_VIDEO_THUMB_PX, false, cx) {
                    ArtImage::Ready(i) => Some(i),
                    _ => None,
                }
            }),
            NewsVideoSource::YouTube {
                thumbnail_url,
                fallback_thumbnail_url,
                ..
            } => match art_image(thumbnail_url, NEWS_VIDEO_THUMB_PX, false, cx) {
                ArtImage::Ready(i) => Some(i),
                ArtImage::Missing => {
                    match art_image(fallback_thumbnail_url, NEWS_VIDEO_THUMB_PX, false, cx) {
                        ArtImage::Ready(i) => Some(i),
                        _ => None,
                    }
                }
                ArtImage::Loading => None,
            },
        };
        img_el.map(|i| {
            let mut styled = i.size_full().object_fit(ObjectFit::Cover);
            if let Some(cache) = &self.image_cache {
                styled = styled.image_cache(cache);
            }
            styled.into_any_element()
        })
    }
}

fn theater_stage_size(window: &Window) -> (f32, f32) {
    let frame = crate::style::visible_bounds(window);
    let rem_px = f32::from(window.rem_size()).max(1.0);
    let avail_w = f32::from(frame.size.width) / rem_px;
    let avail_h = f32::from(frame.size.height) / rem_px;
    // Spotlight at ~78% of the window (capped at 80 rem, up to 1080p
    // physical decode) while leaving room for the bottom controls bar.
    let max_stage_h = (avail_h * 0.78 - 3.5).max(12.0);
    let w = (avail_w * 0.78)
        .min(THEATER_MAX_W_REM)
        .min(max_stage_h * 16.0 / 9.0)
        .max(24.0);
    (w, w * 9.0 / 16.0)
}

impl Render for NewsVideoPlayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.window_handle = Some(window.window_handle());
        if self.suspended {
            self.suspended = false;
            self.begin(cx);
        }

        let theme = cx.theme();
        let bg = theme.muted;
        let fs_bg = theme.background;
        let card_bg = theme.popover;
        let border = theme.border;
        let overlay_bg = fs_bg.opacity(0.85);
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let radius = theme.radius;

        let seen = self.seen.clone();
        let width_cell = self.width.clone();
        let scale = window.scale_factor();

        let picture: AnyElement = if let Some(frame) = &self.frame {
            img(frame.clone())
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element()
        } else if let Some(still) = self.render_still(cx) {
            still
        } else {
            div().size_full().bg(bg).into_any_element()
        };

        let status_overlay: Option<AnyElement> = match &self.state {
            PlayerState::Resolving | PlayerState::Starting | PlayerState::InstallingYtDlp => {
                let label = if self.state == PlayerState::InstallingYtDlp {
                    t("ui.news.installing_ytdlp")
                } else {
                    t("ui.news.video_loading")
                };
                Some(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .rounded_md()
                        .bg(overlay_bg)
                        .border_1()
                        .border_color(border)
                        .child(Spinner::new().small())
                        .child(div().text_xs().text_color(fg).child(label))
                        .into_any_element(),
                )
            }
            PlayerState::Paused => Some(
                div()
                    .p_3()
                    .rounded_full()
                    .bg(overlay_bg)
                    .border_1()
                    .border_color(border)
                    .child(Icon::new(IconName::Play).large().text_color(fg))
                    .into_any_element(),
            ),
            PlayerState::MissingYtDlp => {
                let open_url = crate::web_url(self.source.external_url());
                Some(
                    v_flex()
                        .max_w(rems(28.))
                        .items_center()
                        .gap_2p5()
                        .p_4()
                        .rounded_md()
                        .bg(overlay_bg)
                        .border_1()
                        .border_color(border)
                        .child(
                            div()
                                .text_xs()
                                .text_color(fg)
                                .child(t("ui.news.ytdlp_missing")),
                        )
                        .child(
                            h_flex()
                                .flex_wrap()
                                .items_center()
                                .justify_center()
                                .gap_2()
                                .child(
                                    Button::new("news-video-install-ytdlp")
                                        .small()
                                        .primary()
                                        .icon(IconName::Download)
                                        .label(t("ui.news.install_ytdlp"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.install_ytdlp(cx);
                                        })),
                                )
                                .when_some(open_url, |r, url| {
                                    r.child(
                                        Button::new("news-video-fallback-open")
                                            .small()
                                            .outline()
                                            .icon(IconName::ExternalLink)
                                            .label(t("ui.news.watch_youtube"))
                                            .on_click(move |_, _, cx| cx.open_url(&url)),
                                    )
                                }),
                        )
                        .into_any_element(),
                )
            }
            PlayerState::MissingFfmpeg | PlayerState::Failed(_) => {
                let message = match &self.state {
                    PlayerState::MissingFfmpeg => t("ui.news.ffmpeg_missing"),
                    PlayerState::Failed(err) => err.clone(),
                    _ => SharedString::default(),
                };
                let open_url = crate::web_url(self.source.external_url());
                let open_label = if self.source.is_youtube() {
                    t("ui.news.watch_youtube")
                } else {
                    t("ui.news.open_video")
                };
                Some(
                    v_flex()
                        .max_w(rems(28.))
                        .items_center()
                        .gap_2p5()
                        .p_4()
                        .rounded_md()
                        .bg(overlay_bg)
                        .border_1()
                        .border_color(border)
                        .child(div().text_xs().text_color(fg).child(message))
                        .child(
                            h_flex()
                                .flex_wrap()
                                .items_center()
                                .justify_center()
                                .gap_2()
                                .when_some(open_url, |r, url| {
                                    r.child(
                                        Button::new("news-video-fallback-open")
                                            .small()
                                            .primary()
                                            .icon(IconName::ExternalLink)
                                            .label(open_label)
                                            .on_click(move |_, _, cx| cx.open_url(&url)),
                                    )
                                })
                                .child(
                                    Button::new("news-video-retry")
                                        .small()
                                        .outline()
                                        .label(t("ui.trailer.try_again"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let NewsVideoSource::YouTube { video_id, .. } =
                                                &this.source
                                            {
                                                backend(cx).invalidate_youtube_stream(video_id);
                                            }
                                            this.resolved_stream = None;
                                            this.begin(cx);
                                        })),
                                ),
                        )
                        .into_any_element(),
                )
            }
            PlayerState::Playing => None,
        };

        let is_playing = self.playing();
        let has_sound = self.ffmpeg.is_some_and(|f| f.sound);
        let muted_now = self.muted || !has_sound;
        let open_url = crate::web_url(self.source.external_url());
        let open_label = if self.source.is_youtube() {
            t("ui.news.watch_youtube")
        } else {
            t("ui.news.open_video")
        };
        let is_theater = self.theater;
        let on_close = self.on_close.clone();

        let (stage_w_rem, stage_h_rem) = if is_theater {
            theater_stage_size(window)
        } else {
            (VIDEO_CARD_MAX_W_REM, VIDEO_CARD_H_REM)
        };

        let stage = div()
            .id(if is_theater {
                "news-video-stage-theater"
            } else {
                "news-video-stage"
            })
            .relative()
            .w_full()
            .h(rems(stage_h_rem))
            .when(!is_theater, |d| {
                d.rounded(radius).border_1().border_color(border)
            })
            .overflow_hidden()
            .bg(bg)
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                if matches!(
                    this.state,
                    PlayerState::Playing | PlayerState::Paused | PlayerState::Starting
                ) {
                    this.toggle(cx);
                }
            }))
            .child(picture)
            .child(
                canvas(
                    move |bounds, _, _| {
                        seen.set(Some(Instant::now()));
                        let w = (f32::from(bounds.size.width) * scale).round() as u32;
                        if w > 0 {
                            width_cell.set(w);
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .when_some(status_overlay, |stage, overlay| {
                stage.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(overlay),
                )
            });

        let controls = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        Button::new(if is_theater {
                            "news-video-fs-toggle"
                        } else {
                            "news-video-toggle"
                        })
                        .xsmall()
                        .outline()
                        .icon(if is_playing {
                            IconName::Pause
                        } else {
                            IconName::Play
                        })
                        .label(if is_playing {
                            t("ui.trailer.pause")
                        } else {
                            t("ui.trailer.play")
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.toggle(cx))),
                    )
                    .when(has_sound, |r| {
                        r.child(
                            Button::new(if is_theater {
                                "news-video-fs-mute"
                            } else {
                                "news-video-mute"
                            })
                            .xsmall()
                            .ghost()
                            .icon(if muted_now {
                                IconName::VolumeOff
                            } else {
                                IconName::Volume2
                            })
                            .tooltip(if muted_now {
                                t("ui.trailer.unmute")
                            } else {
                                t("ui.trailer.mute")
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_mute(cx))),
                        )
                    })
                    .child(
                        Button::new(if is_theater {
                            "news-video-fs-exit"
                        } else {
                            "news-video-fs-enter"
                        })
                        .xsmall()
                        .ghost()
                        .icon(if is_theater {
                            IconName::Minimize
                        } else {
                            IconName::Maximize2
                        })
                        .tooltip(if is_theater {
                            t("ui.news.video_exit_fullscreen")
                        } else {
                            t("ui.news.video_fullscreen")
                        })
                        .on_click(
                            cx.listener(|this, _, window, cx| this.toggle_theater(window, cx)),
                        ),
                    )
                    .child(
                        Button::new(if is_theater {
                            "news-video-fs-close"
                        } else {
                            "news-video-close"
                        })
                        .xsmall()
                        .ghost()
                        .icon(IconName::X)
                        .tooltip(t("ui.news.video_close"))
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.exit_theater(cx);
                                on_close(window, cx);
                            },
                        )),
                    ),
            )
            .when_some(open_url, |r, url| {
                r.child(
                    Button::new(if is_theater {
                        "news-video-fs-open-ext"
                    } else {
                        "news-video-open-ext"
                    })
                    .xsmall()
                    .ghost()
                    .icon(IconName::ExternalLink)
                    .label(open_label)
                    .on_click(move |_, _, cx| cx.open_url(&url)),
                )
            });

        if is_theater {
            let frame = crate::style::visible_bounds(window);
            let blurred_backdrop = self
                .source
                .backdrop_thumb_url()
                .and_then(|url| crate::art::ambient(url, cx))
                .map(|amb| {
                    let mut backdrop = img(amb.backdrop)
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .opacity(0.32);
                    let cache =
                        crate::surface::backdrop_cache(cx).or_else(|| self.image_cache.clone());
                    if let Some(cache) = cache {
                        backdrop = backdrop.image_cache(&cache);
                    }
                    div().absolute().inset_0().overflow_hidden().child(backdrop)
                });
            let overlay = deferred(
                anchored()
                    .position_mode(AnchoredPositionMode::Window)
                    .position(frame.origin)
                    .child(
                        div()
                            .id("news-video-theater-backdrop")
                            .relative()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(frame.size.width)
                            .h(frame.size.height)
                            .bg(fs_bg.opacity(0.84))
                            .occlude()
                            .track_focus(&self.theater_focus)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.exit_theater(cx);
                            }))
                            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                                match ev.keystroke.key.as_str() {
                                    "escape" | "f" => {
                                        this.exit_theater(cx);
                                        cx.stop_propagation();
                                    }
                                    "space" => {
                                        this.toggle(cx);
                                        cx.stop_propagation();
                                    }
                                    "m" => {
                                        this.toggle_mute(cx);
                                        cx.stop_propagation();
                                    }
                                    _ => {}
                                }
                            }))
                            .children(blurred_backdrop)
                            .child(
                                v_flex()
                                    .id("news-video-theater-card")
                                    .relative()
                                    .w(rems(stage_w_rem))
                                    .rounded_lg()
                                    .overflow_hidden()
                                    .border_1()
                                    .border_color(border)
                                    .bg(card_bg)
                                    .shadow_2xl()
                                    .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(|_, _, cx| cx.stop_propagation())
                                    .child(stage)
                                    .child(
                                        div()
                                            .w_full()
                                            .px_3()
                                            .py_2()
                                            .border_t_1()
                                            .border_color(border)
                                            .bg(card_bg)
                                            .child(controls),
                                    ),
                            ),
                    ),
            )
            .with_priority(1);

            return v_flex()
                .w_full()
                .max_w(rems(VIDEO_CARD_MAX_W_REM))
                .h(rems(VIDEO_CARD_H_REM))
                .rounded(radius)
                .bg(bg)
                .child(overlay);
        }

        v_flex()
            .w_full()
            .max_w(rems(VIDEO_CARD_MAX_W_REM))
            .gap_1p5()
            .child(stage)
            .child(controls)
            .when(!has_sound && self.ffmpeg.is_some_and(|f| f.found), |v| {
                v.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(t("ui.trailer.no_sound")),
                )
            })
    }
}
