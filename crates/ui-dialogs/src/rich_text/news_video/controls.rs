//! Shared seek, audio and playback controls for the article and fullscreen player.
use super::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Bounds, InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Styled as _, canvas,
    div, relative, rems,
};
use irori_ui::i18n::t;

fn clock(time: Duration) -> String {
    let s = time.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

impl NewsVideoPlayer {
    // The host also updates this entity to release the decoder on close.
    fn close_later(&self, window: &mut Window, cx: &mut Context<Self>) {
        let close = self.on_close.clone();
        window.defer(cx, move |w, cx| close(w, cx));
    }
    pub(super) fn shortcut(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match e.keystroke.key.as_str() {
            "escape" if self.theater => self.exit_theater(window, cx),
            "escape" => self.close_later(window, cx),
            "f" => self.toggle_theater(window, cx),
            "m" => self.toggle_mute(cx),
            "space" => self.toggle(cx),
            "left" | "right" if self.resolved_stream.is_some() => {
                self.skip(if e.keystroke.key == "left" { -10 } else { 10 }, cx)
            }
            "up" | "down" => {
                self.volume = (self.volume + if e.keystroke.key == "up" { 0.05 } else { -0.05 })
                    .clamp(0., 1.);
                self.muted = self.volume == 0.;
                self.send_volume(cx);
            }
            _ => return,
        }
        self.wake(cx);
        cx.stop_propagation();
    }
    fn slide(&mut self, audio: bool, ratio: f32, commit: bool, cx: &mut Context<Self>) {
        self.wake(cx);
        if audio {
            self.volume = ratio;
            self.muted = ratio <= 0.;
            self.send_volume(cx);
        } else if let Some(end) = self.duration() {
            if commit {
                self.pending_seek = None;
                self.seek(end.mul_f32(ratio), cx);
            } else {
                self.pending_seek = Some(ratio);
                cx.notify();
            }
        }
    }
    fn track(&self, audio: bool, progress: f32, cx: &mut Context<Self>) -> AnyElement {
        let area = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let rect = area.clone();
        let read = move |x: Pixels| {
            let b = area.get();
            ((x - b.left()) / b.size.width).clamp(0., 1.)
        };
        let down = read.clone();
        let drag = read.clone();
        div()
            .id(if audio {
                "news-volume"
            } else {
                "news-progress"
            })
            .relative()
            .when(audio, |r| {
                r.debug_selector(|| "player-volume".into()).w(rems(4.5))
            })
            .when(!audio, |r| r.w_full())
            .h(rems(1.))
            .cursor_pointer()
            .flex()
            .items_center()
            .child(
                div()
                    .w_full()
                    .rounded_full()
                    .h(rems(0.24))
                    .bg(cx.theme().muted_foreground.opacity(0.42))
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .bg(cx.theme().primary)
                            .w(relative(progress.clamp(0., 1.))),
                    ),
            )
            .child(
                canvas(move |b, _, _| rect.set(b), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    this.dragging = Some(audio);
                    this.slide(audio, down(e.position.x), false, cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                if this.dragging == Some(audio) && e.pressed_button == Some(MouseButton::Left) {
                    this.slide(audio, drag(e.position.x), false, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseUpEvent, _, cx| {
                    if this.dragging == Some(audio) {
                        this.dragging = None;
                        this.slide(audio, read(e.position.x), true, cx);
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    if this.dragging == Some(audio) {
                        this.dragging = None;
                        if let Some(f) = this.pending_seek.take() {
                            this.slide(audio, f, true, cx);
                        }
                    }
                }),
            )
            .into_any_element()
    }

    fn settings_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().downgrade();
        let speed = self.speed;
        let quality = self.quality;
        let heights = self
            .resolved_stream
            .as_ref()
            .map(|s| s.available_heights.clone())
            .unwrap_or_default();
        Button::new("video-settings")
            .debug_selector(|| "player-settings".into())
            .small()
            .ghost()
            .icon(IconName::Settings)
            .tooltip(t("ui.media.settings"))
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.label(t("ui.media.speed"));
                for rate in [0.5, 0.75, 1., 1.25, 1.5, 2.] {
                    let player = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(format!("{rate}×"))
                            .checked(speed == rate)
                            .on_click(move |_, _, cx| {
                                if let Err(error) = player.update(cx, |v, cx| {
                                    if v.speed != rate {
                                        v.speed = rate;
                                        if v.playing() || v.state == PlayerState::Paused {
                                            v.seek(v.position, cx);
                                        }
                                    }
                                }) {
                                    tracing::debug!("News view closed: {error}");
                                }
                            }),
                    );
                }
                if !heights.is_empty() {
                    menu = menu.separator().label(t("ui.media.quality"));
                    for q in std::iter::once(0).chain(heights.iter().copied()) {
                        let player = view.clone();
                        let label = if q == 0 {
                            t("ui.media.auto")
                        } else {
                            format!("{q}p").into()
                        };
                        menu = menu.item(PopupMenuItem::new(label).checked(quality == q).on_click(
                            move |_, _, cx| {
                                if let Err(error) = player.update(cx, |v, cx| {
                                    if v.quality != q {
                                        v.quality = q;
                                        v.resolved_stream = None;
                                        v.seek(v.position, cx);
                                    }
                                }) {
                                    tracing::debug!("News view closed: {error}");
                                }
                            },
                        ));
                    }
                }
                menu
            })
            .into_any_element()
    }
    pub(super) fn controls(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let btn = |id, icon, tip| Button::new(id).small().ghost().icon(icon).tooltip(tip);
        let sound = self.ffmpeg.is_some_and(|f| f.sound);
        let muted = self.muted || self.volume == 0.;
        let end = self.duration();
        let pos = self
            .pending_seek
            .zip(end)
            .map_or(self.position, |(p, d)| d.mul_f32(p));
        let time = match end {
            Some(d) => format!("{} / {}", clock(pos), clock(d)),
            None => clock(pos),
        };
        let (icon, tip) = if self.state == PlayerState::Ended {
            (IconName::RotateCcw, t("ui.media.replay"))
        } else if self.playing() {
            (IconName::Pause, t("ui.trailer.pause"))
        } else {
            (IconName::Play, t("ui.trailer.play"))
        };
        let row = h_flex()
            .w_full()
            .items_center()
            .gap_1()
            .child(
                btn("news-video-toggle", icon, tip)
                    .on_click(cx.listener(|v, _, _, cx| v.toggle(cx))),
            )
            .when(width >= 30. && self.resolved_stream.is_some(), |r| {
                r.child(
                    btn("video-rewind", IconName::ArrowLeft, t("ui.media.back"))
                        .on_click(cx.listener(|v, _, _, cx| v.skip(-10, cx))),
                )
                .child(
                    btn("video-forward", IconName::ArrowRight, t("ui.media.forward"))
                        .on_click(cx.listener(|v, _, _, cx| v.skip(10, cx))),
                )
            })
            .when(sound, |r| {
                r.child(
                    btn(
                        "news-video-mute",
                        if muted {
                            IconName::VolumeOff
                        } else {
                            IconName::Volume2
                        },
                        if muted {
                            t("ui.trailer.unmute")
                        } else {
                            t("ui.trailer.mute")
                        },
                    )
                    .debug_selector(|| "player-mute".into())
                    .on_click(cx.listener(|v, _, _, cx| v.toggle_mute(cx))),
                )
                .when(width >= 26., |r| {
                    r.child(self.track(true, if muted { 0. } else { self.volume }, cx))
                })
            })
            .child(div().text_xs().pl_1().min_w_0().truncate().child(time))
            .child(div().flex_1())
            .when_some(irori_ui::web_url(self.source.external_url()), |r, url| {
                let tip = if self.source.is_youtube() {
                    t("ui.news.watch_youtube")
                } else {
                    t("ui.news.open_video")
                };
                r.child(
                    btn("news-video-open-ext", IconName::ExternalLink, tip.clone())
                        .when(width >= 45. || self.resolved_stream.is_none(), |b| {
                            b.label(tip)
                        })
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                )
            })
            .child(self.settings_menu(cx))
            .child(
                btn(
                    "news-video-fullscreen",
                    if self.theater {
                        IconName::Minimize
                    } else {
                        IconName::Maximize2
                    },
                    if self.theater {
                        t("ui.news.video_exit_fullscreen")
                    } else {
                        t("ui.news.video_fullscreen")
                    },
                )
                .debug_selector(|| "player-expand".into())
                .on_click(cx.listener(|v, _, w, cx| v.toggle_theater(w, cx))),
            )
            .child(
                btn("news-video-close", IconName::X, t("ui.news.video_close"))
                    .debug_selector(|| "player-close".into())
                    .on_click(cx.listener(move |v, _, w, cx| {
                        if v.theater {
                            v.exit_theater(w, cx);
                        }
                        v.close_later(w, cx);
                    })),
            );
        v_flex()
            .w_full()
            .when_some(end, |d, total| {
                d.child(self.track(false, pos.as_secs_f32() / total.as_secs_f32(), cx))
            })
            .child(row)
            .into_any_element()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formats_long_and_short_videos() {
        assert_eq!(clock(Duration::from_secs(3632)), "1:00:32");
        assert_eq!(clock(Duration::from_secs(89)), "1:29");
    }
}
