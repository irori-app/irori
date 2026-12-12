//! Compact native media mini-player pill in the Desktop top bar next to
//! Downloads.
//!
//! Observes only `Models::now_playing` (and `art_store` for remote album art)
//! so track changes redraw only this pill. Scrolling the mouse wheel over the
//! pill adjusts the active player's volume up or down. Hides completely when
//! no system media player is active.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Entity, InteractiveElement as _, IntoElement, MouseButton, ObjectFit,
    ParentElement as _, Render, ScrollWheelEvent, SharedString, StatefulInteractiveElement as _,
    Styled as _, StyledImage as _, Subscription, Task, Window, div, rems,
};
use irori_ui::art::LruImageCache;
use irori_ui::models::{models, now_playing_art_img};

/// Volume step per mouse wheel notch, in percent.
const WHEEL_VOLUME_STEP: i32 = 5;
/// How long the pill shows the updated volume percentage after scrolling.
const VOLUME_FLASH_DURATION: Duration = Duration::from_millis(1100);

pub(crate) struct TitleBarMediaPill {
    images: Entity<LruImageCache>,
    show_volume: bool,
    volume_flash: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl TitleBarMediaPill {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let m = models(cx).clone();
        Self {
            images: LruImageCache::new(4, cx),
            show_volume: false,
            volume_flash: None,
            _subscriptions: vec![
                cx.observe(&m.now_playing, |_, _, cx| cx.notify()),
                cx.observe(&irori_ui::art::art_store(cx), |_, _, cx| cx.notify()),
            ],
        }
    }

    fn on_scroll_volume(
        &mut self,
        event: &ScrollWheelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dy = f32::from(event.delta.pixel_delta(window.line_height()).y);
        if dy.abs() < 0.01 {
            return;
        }
        cx.stop_propagation();
        let step = if dy > 0.0 {
            WHEEL_VOLUME_STEP
        } else {
            -WHEEL_VOLUME_STEP
        };
        let b = irori_ui::backend(cx);
        irori_ui::run(cx, async move { b.now_playing_step_volume(step).await }).detach();
        self.show_volume = true;
        self.volume_flash = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(VOLUME_FLASH_DURATION).await;
            let _ = this.update(cx, |this, cx| {
                this.show_volume = false;
                this.volume_flash = None;
                cx.notify();
            });
        }));
        cx.notify();
    }
}

impl Render for TitleBarMediaPill {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = models(cx).now_playing.read(cx).state.clone();
        let Some(player) = state.active_player().cloned() else {
            return div();
        };

        let thumb_px = irori_ui::components::physical_width(rems(1.3), window);
        let art = now_playing_art_img(thumb_px, cx);
        let theme = cx.theme();
        let dark = theme.mode.is_dark();
        let primary = theme.primary;
        let pill_bg = if dark {
            theme.secondary.opacity(0.72)
        } else {
            theme.background.opacity(0.78)
        };
        let border_color = if player.playing {
            primary.opacity(if dark { 0.45 } else { 0.38 })
        } else {
            irori_ui::surface::hairline_strong(cx)
        };
        let hover_bg = theme.foreground.opacity(if dark { 0.12 } else { 0.08 });
        let fg = theme.foreground;
        let muted = theme.muted_foreground;

        let play_icon = if player.playing {
            IconName::Pause
        } else {
            IconName::Play
        };
        let title_text = if player.title.is_empty() {
            player.identity.clone()
        } else {
            player.title.clone()
        };
        let vol_suffix = player
            .volume_percent
            .map(|pct| format!(" · {pct}%"))
            .unwrap_or_default();
        let tip = if player.artist.is_empty() {
            SharedString::from(format!(
                "{} ({}){}",
                title_text, player.identity, vol_suffix
            ))
        } else {
            SharedString::from(format!(
                "{} · {} ({}){}",
                title_text, player.artist, player.identity, vol_suffix
            ))
        };
        let multi = state.players.len() > 1;
        let has_art = art.is_some();

        div().flex_shrink(1.).min_w_0().child(
            h_flex()
                .id("title-bar-media-pill")
                .debug_selector(|| "title-bar-media-pill".into())
                .h(rems(1.75))
                .min_w_0()
                .pl_1()
                .pr_1()
                .gap_1p5()
                .items_center()
                .rounded_full()
                .bg(pill_bg)
                .border_1()
                .border_color(border_color)
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_scroll_wheel(cx.listener(|this, e: &ScrollWheelEvent, w, cx| {
                    this.on_scroll_volume(e, w, cx);
                }))
                .child(
                    h_flex()
                        .id("title-bar-media-info")
                        .min_w_0()
                        .gap_1p5()
                        .items_center()
                        .when(multi, |d| {
                            d.cursor_pointer().on_click(|_, _, cx| {
                                cx.stop_propagation();
                                irori_ui::backend(cx).now_playing_cycle_player();
                            })
                        })
                        .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                        .child(
                            div()
                                .size(rems(1.3))
                                .flex_shrink_0()
                                .rounded_full()
                                .overflow_hidden()
                                .bg(theme.muted)
                                .flex()
                                .items_center()
                                .justify_center()
                                .when_some(art, |d, img| {
                                    d.child(
                                        img.image_cache(&self.images)
                                            .size_full()
                                            .rounded_full()
                                            .object_fit(ObjectFit::Cover),
                                    )
                                })
                                .when(!has_art, |d| {
                                    d.child(Icon::new(IconName::Music).xsmall().text_color(muted))
                                }),
                        )
                        .when(self.show_volume, |d| {
                            let pct = player.volume_percent.unwrap_or(100);
                            let vol_icon = if pct == 0 {
                                IconName::VolumeX
                            } else {
                                IconName::Volume2
                            };
                            d.child(
                                h_flex()
                                    .gap_1()
                                    .items_center()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(primary)
                                    .child(Icon::new(vol_icon).xsmall())
                                    .child(format!("{pct}%")),
                            )
                        })
                        .when(!self.show_volume, |d| {
                            d.child(
                                div()
                                    .max_w(rems(8.5))
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(fg)
                                    .child(title_text),
                            )
                        }),
                )
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap_0p5()
                        .child(
                            h_flex()
                                .id("title-bar-media-prev")
                                .size(rems(1.3))
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .text_color(muted)
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover_bg).text_color(fg))
                                .child(Icon::new(IconName::SkipBack).xsmall())
                                .on_click(|_, _, cx| {
                                    cx.stop_propagation();
                                    let b = irori_ui::backend(cx);
                                    irori_ui::run(
                                        cx,
                                        async move { b.now_playing_previous().await },
                                    )
                                    .detach();
                                }),
                        )
                        .child(
                            h_flex()
                                .id("title-bar-media-play")
                                .size(rems(1.35))
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .text_color(if player.playing { primary } else { fg })
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover_bg).text_color(fg))
                                .child(Icon::new(play_icon).xsmall())
                                .on_click(|_, _, cx| {
                                    cx.stop_propagation();
                                    let b = irori_ui::backend(cx);
                                    irori_ui::run(
                                        cx,
                                        async move { b.now_playing_play_pause().await },
                                    )
                                    .detach();
                                }),
                        )
                        .child(
                            h_flex()
                                .id("title-bar-media-next")
                                .size(rems(1.3))
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .text_color(muted)
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover_bg).text_color(fg))
                                .child(Icon::new(IconName::SkipForward).xsmall())
                                .on_click(|_, _, cx| {
                                    cx.stop_propagation();
                                    let b = irori_ui::backend(cx);
                                    irori_ui::run(cx, async move { b.now_playing_next().await })
                                        .detach();
                                }),
                        ),
                ),
        )
    }
}
