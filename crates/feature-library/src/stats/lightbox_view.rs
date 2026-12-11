//! Native Lightbox overlay for Memories -> Captures and linked Journal
//! screenshots. Supports Escape / Left / Right keyboard navigation (wired via
//! `StatsView::on_key_down`), backdrop click-to-close, clip playback handoff,
//! folder reveal, and jumping to the game page.

use std::path::Path;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, MouseButton, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, px, rems,
};
use irori_ui::components::{
    ArtImage, GameCover, art_image, art_img, art_loading, art_missing, clip_length,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, visible_size};
use irori_ui::surface::{glass_panel, hairline_color};
use irori_ui::{Route, models, navigate};

use super::album_view::game_art;
use super::{StatsView, text};

impl StatsView {
    /// Open the native Lightbox at `index` within `self.album_shown`.
    pub(super) fn open_lightbox(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index < self.album_shown.len() {
            self.lightbox = Some(index);
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    /// Open a screenshot by filesystem path in the Lightbox when present in the
    /// current period's `album_shown`, otherwise fall back to the system viewer.
    pub(super) fn open_lightbox_path(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(ix) = self
            .album_shown
            .iter()
            .position(|shot| shot.path.as_ref() == path)
        {
            self.open_lightbox(ix, window, cx);
        } else {
            cx.open_with_system(path);
        }
    }

    /// Move to the previous (`-1`) or next (`1`) item in `album_shown`.
    pub(super) fn step_lightbox(&mut self, by: isize, cx: &mut Context<Self>) {
        let len = self.album_shown.len();
        if len <= 1 {
            return;
        }
        if let Some(current) = self.lightbox {
            let next = (current as isize + by).rem_euclid(len as isize) as usize;
            self.lightbox = Some(next);
            cx.notify();
        }
    }

    /// Dismiss the native Lightbox overlay.
    pub(super) fn close_lightbox(&mut self, cx: &mut Context<Self>) {
        if self.lightbox.take().is_some() {
            cx.notify();
        }
    }

    /// Full-window dark scrim with centered glass Lightbox card.
    pub(super) fn render_lightbox(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(shot) = self.album_shown.get(index).cloned() else {
            return div().into_any_element();
        };
        let total = self.album_shown.len();
        let has_nav = total > 1;
        let library = models(cx).library.read(cx).snapshot.clone();
        let game = library.get(&shot.id).cloned();
        let title: SharedString = game
            .as_ref()
            .map(|g| g.title.clone().into())
            .unwrap_or_else(|| shot.id.app_name.to_string().into());
        let date = text::long_date(shot.day);
        let clip_dur = shot.video.then(|| clip_length(&shot.path)).flatten();
        let subtitle: SharedString = match (shot.video, clip_dur.as_deref()) {
            (true, Some(length)) => t_args(
                "library.stats.album.clip_length_date",
                &[("length", length), ("date", &date)],
            ),
            (true, None) => t_args("library.stats.album.clip_date", &[("date", &date)]),
            (false, _) => date,
        };

        let physical = {
            let vis_w: f32 = visible_size(window).width.into();
            ((vis_w * 0.85 * window.scale_factor()).ceil() as u32).max(1280)
        };
        let contain = |img: gpui_kit::Img| {
            img.size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element()
        };
        let picture = match art_image(&shot.url, physical, false, cx) {
            ArtImage::Ready(img) => contain(img),
            ArtImage::Loading => art_loading(),
            ArtImage::Missing if shot.video => {
                match game_art(&shot, &library).and_then(|url| art_img(&url, physical, false, cx)) {
                    Some(img) => contain(img),
                    None => art_missing(cx),
                }
            }
            ArtImage::Missing => art_missing(cx),
        };

        let theme = cx.theme();
        let (radius, hairline, muted, secondary, mono) = (
            theme.radius_lg,
            hairline_color(cx),
            theme.muted_foreground,
            theme.secondary,
            theme.mono_font_family.clone(),
        );

        let play_path = shot.path.clone();
        let play_overlay = shot.video.then(|| {
            let dur = clip_dur.clone();
            let mono = mono.clone();
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    h_flex()
                        .id("lightbox-play-clip-badge")
                        .keyboard_focusable(cx)
                        .items_center()
                        .gap_2()
                        .px_4()
                        .py_2p5()
                        .rounded_full()
                        .bg(gpui_kit::black().opacity(0.74))
                        .border_1()
                        .border_color(gpui_kit::white().opacity(0.24))
                        .text_color(gpui_kit::white())
                        .cursor_pointer()
                        .hover(|s| s.bg(gpui_kit::black().opacity(0.88)))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            cx.open_with_system(&play_path);
                        })
                        .child(Icon::new(IconName::Play).size_5())
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .child(t("library.stats.lightbox.play_clip")),
                        )
                        .when_some(dur, |row, length| {
                            row.child(
                                div()
                                    .font_family(mono)
                                    .text_xs()
                                    .text_color(gpui_kit::white().opacity(0.8))
                                    .child(length),
                            )
                        }),
                )
        });

        let nav_button = |id: &'static str,
                          icon: IconName,
                          label: SharedString,
                          step: isize,
                          cx: &mut Context<Self>| {
            div()
                .id(id)
                .keyboard_focusable(cx)
                .size_10()
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui_kit::black().opacity(0.64))
                .border_1()
                .border_color(gpui_kit::white().opacity(0.2))
                .text_color(gpui_kit::white())
                .cursor_pointer()
                .hover(|s| s.bg(gpui_kit::black().opacity(0.84)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.step_lightbox(step, cx);
                }))
                .child(Icon::new(icon).size_5())
                .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
        };

        let prev_btn = has_nav.then(|| {
            div()
                .absolute()
                .left(rems(0.75))
                .top_0()
                .bottom_0()
                .flex()
                .items_center()
                .child(nav_button(
                    "lightbox-prev",
                    IconName::ChevronLeft,
                    t("library.stats.previous"),
                    -1,
                    cx,
                ))
        });
        let next_btn = has_nav.then(|| {
            div()
                .absolute()
                .right(rems(0.75))
                .top_0()
                .bottom_0()
                .flex()
                .items_center()
                .child(nav_button(
                    "lightbox-next",
                    IconName::ChevronRight,
                    t("library.stats.next"),
                    1,
                    cx,
                ))
        });

        let reveal_path = shot.path.clone();
        let open_path = shot.path.clone();
        let game_id = shot.id.clone();
        let open_icon = if shot.video {
            IconName::Play
        } else {
            IconName::ExternalLink
        };
        let open_label = if shot.video {
            t("library.stats.lightbox.play_clip")
        } else {
            t("library.stats.lightbox.open_externally")
        };

        let footer = h_flex()
            .flex_shrink_0()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .px_4()
            .py_3()
            .border_t_1()
            .border_color(hairline)
            .child(
                h_flex()
                    .flex_1()
                    .min_w(rems(12.))
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_shrink_0()
                            .px_2p5()
                            .py_0p5()
                            .rounded_full()
                            .bg(secondary)
                            .border_1()
                            .border_color(hairline)
                            .font_family(mono)
                            .text_xs()
                            .font_semibold()
                            .child(format!("{} / {total}", index + 1)),
                    )
                    .children(game.map(|g| GameCover::new(g).width(rems(1.75)).radius(px(4.))))
                    .child(
                        v_flex()
                            .min_w_0()
                            .child(div().truncate().text_sm().font_semibold().child(title))
                            .child(div().truncate().text_xs().text_color(muted).child(subtitle)),
                    ),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("lightbox-reveal")
                            .ghost()
                            .small()
                            .rounded_full()
                            .icon(Icon::new(IconName::FolderOpen))
                            .label(t("library.stats.album.show_in_folder"))
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                cx.reveal_path(&reveal_path);
                            }),
                    )
                    .child(
                        Button::new("lightbox-open-game")
                            .ghost()
                            .small()
                            .rounded_full()
                            .icon(Icon::new(IconName::Gamepad2))
                            .label(t("library.stats.journal.open_game"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.close_lightbox(cx);
                                navigate(Route::Game(game_id.clone()), cx);
                            })),
                    )
                    .child(
                        Button::new("lightbox-open-external")
                            .outline()
                            .small()
                            .rounded_full()
                            .icon(Icon::new(open_icon))
                            .label(open_label)
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                cx.open_with_system(&open_path);
                            }),
                    )
                    .child(
                        Button::new("lightbox-close")
                            .ghost()
                            .small()
                            .rounded_full()
                            .icon(Icon::new(IconName::X))
                            .label(t("library.stats.lightbox.close"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.close_lightbox(cx);
                            })),
                    ),
            );

        div()
            .id("memories-lightbox-scrim")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .p_8()
            .bg(gpui_kit::black().opacity(0.84))
            .on_click(cx.listener(|this, _, _, cx| this.close_lightbox(cx)))
            .child(
                glass_panel(radius, cx)
                    .id("memories-lightbox-card")
                    .flex()
                    .flex_col()
                    .w_full()
                    .max_w(rems(68.))
                    .h_full()
                    .max_h(rems(46.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .p_3()
                            .bg(gpui_kit::black().opacity(0.45))
                            .child(
                                div()
                                    .size_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(picture),
                            )
                            .children(play_overlay)
                            .children(prev_btn)
                            .children(next_btn),
                    )
                    .child(footer),
            )
            .into_any_element()
    }
}
