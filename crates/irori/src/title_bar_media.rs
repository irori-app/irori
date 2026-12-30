//! Compact native media mini-player pill in the Desktop top bar next to
//! Downloads.
//!
//! Shows the active system media player (`Models::now_playing`) or, when no
//! external player is actively playing, Irori's own ambient music
//! (`AmbientMediaController`). If an external player is paused while ambient
//! music is active, clicking the title cycles between them. Scrolling the
//! mouse wheel adjusts the shown source's volume up or down.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, MouseButton,
    ObjectFit, ParentElement as _, Render, ScrollWheelEvent, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Subscription, Task, Window,
    div, rems,
};
use irori_settings_schema::TitleBarMediaMode;
use irori_ui::ambient_media;
use irori_ui::art::LruImageCache;
use irori_ui::i18n::t;
use irori_ui::models::{models, now_playing_art_img};
use irori_ui::theme::UiColors;

/// Volume step per mouse wheel notch, in percent.
const WHEEL_VOLUME_STEP: i32 = 5;
/// How long the pill shows the updated volume percentage after scrolling.
const VOLUME_FLASH_DURATION: Duration = Duration::from_millis(1100);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SourceChoice {
    External {
        can_cycle: bool,
        has_ambient_peer: bool,
        reset_prefer_external: bool,
    },
    Ambient {
        can_cycle: bool,
        reset_prefer_external: bool,
    },
}

pub(crate) fn resolve_source(
    mode: TitleBarMediaMode,
    external_playing: bool,
    has_external: bool,
    external_count: usize,
    has_ambient: bool,
    prefer_external_when_paused: bool,
) -> Option<SourceChoice> {
    match mode {
        TitleBarMediaMode::Off => None,
        TitleBarMediaMode::IroriOnly => has_ambient.then_some(SourceChoice::Ambient {
            can_cycle: false,
            reset_prefer_external: true,
        }),
        TitleBarMediaMode::All => {
            if external_playing {
                Some(SourceChoice::External {
                    can_cycle: external_count > 1,
                    has_ambient_peer: false,
                    reset_prefer_external: true,
                })
            } else if has_ambient {
                if prefer_external_when_paused && has_external {
                    Some(SourceChoice::External {
                        can_cycle: true,
                        has_ambient_peer: true,
                        reset_prefer_external: false,
                    })
                } else {
                    Some(SourceChoice::Ambient {
                        can_cycle: has_external,
                        reset_prefer_external: false,
                    })
                }
            } else if has_external {
                Some(SourceChoice::External {
                    can_cycle: external_count > 1,
                    has_ambient_peer: false,
                    reset_prefer_external: true,
                })
            } else {
                None
            }
        }
    }
}

fn set_title_bar_media(mode: TitleBarMediaMode, cx: &mut App) {
    let backend = irori_ui::backend(cx);
    cx.background_spawn(async move {
        backend.settings.update_app(|s| s.ui.title_bar_media = mode);
    })
    .detach();
}

fn build_context_menu(menu: PopupMenu, cx: &App) -> PopupMenu {
    let current = models(cx).settings.read(cx).app.ui.title_bar_media;
    menu.label(t("shell.media.title_bar"))
        .item(
            PopupMenuItem::new(t("shell.media.mode_all"))
                .checked(current == TitleBarMediaMode::All)
                .on_click(|_, _, cx| {
                    set_title_bar_media(TitleBarMediaMode::All, cx);
                }),
        )
        .item(
            PopupMenuItem::new(t("shell.media.mode_irori_only"))
                .checked(current == TitleBarMediaMode::IroriOnly)
                .on_click(|_, _, cx| {
                    set_title_bar_media(TitleBarMediaMode::IroriOnly, cx);
                }),
        )
        .item(
            PopupMenuItem::new(t("shell.media.mode_off"))
                .checked(current == TitleBarMediaMode::Off)
                .on_click(|_, _, cx| {
                    set_title_bar_media(TitleBarMediaMode::Off, cx);
                }),
        )
}

pub(crate) struct TitleBarMediaPill {
    images: Entity<LruImageCache>,
    show_volume: bool,
    ambient_volume_pct: Option<u32>,
    prefer_external_when_paused: bool,
    volume_flash: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl TitleBarMediaPill {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let m = models(cx).clone();
        let ambient = ambient_media::controller(cx);
        Self {
            images: LruImageCache::new(4, cx),
            show_volume: false,
            ambient_volume_pct: None,
            prefer_external_when_paused: false,
            volume_flash: None,
            _subscriptions: vec![
                cx.observe(&m.now_playing, |_, _, cx| cx.notify()),
                cx.observe(&m.settings, |_, _, cx| cx.notify()),
                cx.observe(&ambient, |_, _, cx| cx.notify()),
                cx.observe(&irori_ui::art::art_store(cx), |_, _, cx| cx.notify()),
            ],
        }
    }

    fn flash_volume(&mut self, cx: &mut Context<Self>) {
        self.show_volume = true;
        self.volume_flash = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(VOLUME_FLASH_DURATION).await;
            let _ = this.update(cx, |this, cx| {
                this.show_volume = false;
                this.ambient_volume_pct = None;
                this.volume_flash = None;
                cx.notify();
            });
        }));
    }

    fn on_scroll_volume(
        &mut self,
        is_ambient: bool,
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
        if is_ambient {
            self.ambient_volume_pct = Some(ambient_media::step_music_volume(step, cx));
        } else {
            let b = irori_ui::backend(cx);
            irori_ui::run(cx, async move { b.hw.now_playing_step_volume(step).await }).detach();
        }
        self.flash_volume(cx);
        cx.notify();
    }
}

struct PillDisplay {
    is_ambient: bool,
    can_cycle: bool,
    playing: bool,
    title_text: String,
    tip: SharedString,
    art: Option<gpui_kit::Img>,
    volume_pct: u32,
    can_skip: bool,
    has_ambient_peer: bool,
    has_multiple_external: bool,
}

struct CtrlBtnStyle {
    fg: gpui_kit::Hsla,
    muted: gpui_kit::Hsla,
    hover_bg: gpui_kit::Hsla,
    is_ambient: bool,
}

fn build_ctrl_btn(
    id: &'static str,
    size: f32,
    icon: IconName,
    color: gpui_kit::Hsla,
    enabled: bool,
    cmd: u8,
    st: CtrlBtnStyle,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let CtrlBtnStyle {
        fg,
        muted,
        hover_bg,
        is_ambient,
    } = st;
    h_flex()
        .id(id)
        .size(rems(size))
        .items_center()
        .justify_center()
        .rounded_full()
        .text_color(if enabled { color } else { muted.opacity(0.35) })
        .when(enabled, |el| {
            el.cursor_pointer()
                .hover(move |s| s.bg(hover_bg).text_color(fg))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    if is_ambient {
                        match cmd {
                            0 => ambient_media::prev_track(cx),
                            1 => ambient_media::toggle_mute(cx),
                            _ => ambient_media::next_track(cx),
                        }
                    } else {
                        let b = irori_ui::backend(cx);
                        irori_ui::run(cx, async move {
                            match cmd {
                                0 => b.hw.now_playing_previous().await,
                                1 => b.hw.now_playing_play_pause().await,
                                _ => b.hw.now_playing_next().await,
                            }
                        })
                        .detach();
                    }
                })
        })
        .child(Icon::new(icon).size(rems(0.95)))
}

fn build_controls(
    playing: bool,
    can_skip: bool,
    primary: gpui_kit::Hsla,
    st: CtrlBtnStyle,
) -> gpui_kit::Div {
    let play_icon = if playing {
        IconName::Pause
    } else {
        IconName::Play
    };
    let (fg, muted) = (st.fg, st.muted);
    let ctrl_btn = |id: &'static str, size: f32, icon: IconName, color, enabled: bool, cmd: u8| {
        build_ctrl_btn(
            id,
            size,
            icon,
            color,
            enabled,
            cmd,
            CtrlBtnStyle {
                fg: st.fg,
                muted: st.muted,
                hover_bg: st.hover_bg,
                is_ambient: st.is_ambient,
            },
        )
    };
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap_0p5()
        .child(ctrl_btn(
            "title-bar-media-prev",
            1.45,
            IconName::SkipBack,
            muted,
            can_skip,
            0,
        ))
        .child(ctrl_btn(
            "title-bar-media-play",
            1.55,
            play_icon,
            if playing { primary } else { fg },
            true,
            1,
        ))
        .child(ctrl_btn(
            "title-bar-media-next",
            1.45,
            IconName::SkipForward,
            muted,
            can_skip,
            2,
        ))
}

impl TitleBarMediaPill {
    fn resolve_display(&mut self, window: &Window, cx: &mut App) -> Option<PillDisplay> {
        let mode = models(cx).settings.read(cx).app.ui.title_bar_media;
        if mode == TitleBarMediaMode::Off {
            self.prefer_external_when_paused = false;
            return None;
        }
        let state = models(cx).now_playing.read(cx).state.clone();
        let external = state.active_player().cloned();
        let external_playing = external.as_ref().is_some_and(|p| p.playing);
        let ambient = ambient_media::try_controller(cx).and_then(|c| c.read(cx).now_playing_pill());

        let Some(choice) = resolve_source(
            mode,
            external_playing,
            external.is_some(),
            state.players.len(),
            ambient.is_some(),
            self.prefer_external_when_paused,
        ) else {
            self.prefer_external_when_paused = false;
            return None;
        };

        let has_multiple_external = mode == TitleBarMediaMode::All && state.players.len() > 1;
        match choice {
            SourceChoice::External {
                can_cycle,
                has_ambient_peer,
                reset_prefer_external,
            } => {
                if reset_prefer_external {
                    self.prefer_external_when_paused = false;
                }
                let player = external.as_ref()?;
                let thumb_px = irori_ui::components::physical_width(rems(1.45), window);
                let art = now_playing_art_img(thumb_px, cx);
                let title = if player.title.is_empty() {
                    player.identity.clone()
                } else {
                    player.title.clone()
                };
                let vol_suffix = player
                    .volume_percent
                    .map(|pct| format!(" · {pct}%"))
                    .unwrap_or_default();
                let tip = if player.artist.is_empty() {
                    SharedString::from(format!("{title} ({}){vol_suffix}", player.identity))
                } else {
                    SharedString::from(format!(
                        "{title} · {} ({}){vol_suffix}",
                        player.artist, player.identity
                    ))
                };
                Some(PillDisplay {
                    is_ambient: false,
                    can_cycle,
                    playing: player.playing,
                    title_text: title,
                    tip,
                    art,
                    volume_pct: player.volume_percent.unwrap_or(100),
                    can_skip: true,
                    has_ambient_peer,
                    has_multiple_external,
                })
            }
            SourceChoice::Ambient {
                can_cycle,
                reset_prefer_external,
            } => {
                if reset_prefer_external {
                    self.prefer_external_when_paused = false;
                }
                let info = ambient?;
                let vol = self
                    .ambient_volume_pct
                    .unwrap_or_else(|| models(cx).settings.read(cx).app.ambient_media.music_volume);
                Some(PillDisplay {
                    is_ambient: true,
                    can_cycle,
                    playing: !info.muted,
                    title_text: info.label.to_string(),
                    tip: SharedString::from(format!("{} · {vol}%", info.label)),
                    art: None,
                    volume_pct: vol,
                    can_skip: info.can_skip && !info.muted,
                    has_ambient_peer: false,
                    has_multiple_external,
                })
            }
        }
    }
}

impl Render for TitleBarMediaPill {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(d) = self.resolve_display(window, cx) else {
            return div();
        };
        let PillDisplay {
            is_ambient,
            can_cycle,
            playing,
            title_text,
            tip,
            art,
            volume_pct,
            can_skip,
            has_ambient_peer,
            has_multiple_external,
        } = d;
        let c = UiColors::of(cx);
        let dark = cx.theme().mode.is_dark();
        let pill_bg = if dark {
            c.secondary.opacity(0.72)
        } else {
            c.bg.opacity(0.78)
        };
        let border_color = if playing {
            c.primary.opacity(if dark { 0.45 } else { 0.38 })
        } else {
            irori_ui::surface::hairline_strong(cx)
        };
        let hover_bg = c.fg.opacity(if dark { 0.12 } else { 0.08 });
        let (fg, muted, primary) = (c.fg, c.muted, c.primary);
        let has_art = art.is_some();

        div().flex_shrink(1.).min_w_0().child(
            h_flex()
                .id("title-bar-media-pill")
                .debug_selector(|| "title-bar-media-pill".into())
                .h(rems(2.0))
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
                .on_scroll_wheel(cx.listener(move |this, e: &ScrollWheelEvent, w, cx| {
                    this.on_scroll_volume(is_ambient, e, w, cx);
                }))
                .context_menu(|menu, _, cx| build_context_menu(menu, cx))
                .child(
                    h_flex()
                        .id("title-bar-media-info")
                        .min_w_0()
                        .gap_1p5()
                        .items_center()
                        .when(can_cycle, |d| {
                            d.cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    if is_ambient {
                                        this.prefer_external_when_paused = true;
                                        cx.notify();
                                    } else if has_ambient_peer {
                                        this.prefer_external_when_paused = false;
                                        if has_multiple_external {
                                            irori_ui::backend(cx).hw.now_playing_cycle_player();
                                        }
                                        cx.notify();
                                    } else {
                                        irori_ui::backend(cx).hw.now_playing_cycle_player();
                                    }
                                }))
                        })
                        .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                        .child(
                            div()
                                .size(rems(1.45))
                                .flex_shrink_0()
                                .rounded_full()
                                .overflow_hidden()
                                .bg(c.muted_bg)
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
                                    d.child(Icon::new(IconName::Music).small().text_color(
                                        if is_ambient && playing {
                                            primary
                                        } else {
                                            muted
                                        },
                                    ))
                                }),
                        )
                        .when(self.show_volume, |d| {
                            let vol_icon = if volume_pct == 0 {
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
                                    .child(Icon::new(vol_icon).small())
                                    .child(format!("{volume_pct}%")),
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
                                    .text_color(if is_ambient && !playing { muted } else { fg })
                                    .child(title_text),
                            )
                        }),
                )
                .child(build_controls(
                    playing,
                    can_skip,
                    primary,
                    CtrlBtnStyle {
                        fg,
                        muted,
                        hover_bg,
                        is_ambient,
                    },
                )),
        )
    }
}

#[cfg(test)]
#[path = "title_bar_media_tests.rs"]
mod tests;
