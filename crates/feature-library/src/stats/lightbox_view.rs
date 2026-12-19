//! Native Lightbox overlay for Memories -> Captures and linked Journal screenshots.

use std::path::Path;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_ui::UiColors;
use irori_ui::components::{CapsuleBtnVariant, Pill, RowClickFn, clip_length};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, visible_size};
use irori_ui::surface::glass_panel;
use irori_ui::{Route, models, navigate};

use super::album_view::{dark_scrim_pill, shot_picture};
use super::hero::{
    abs_fill, action_btn, between, cover_thumb, flex_center, game_title, label_stack, mono_xs,
    muted_xs, row_mid, stop_left, text_tip, trunc, wrap_row,
};
use super::{StatsView, text};

impl StatsView {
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

    pub(super) fn step_lightbox(&mut self, by: isize, cx: &mut Context<Self>) {
        let len = self.album_shown.len();
        if len <= 1 {
            return;
        }
        if let Some(current) = self.lightbox {
            self.lightbox = Some((current as isize + by).rem_euclid(len as isize) as usize);
            cx.notify();
        }
    }

    pub(super) fn close_lightbox(&mut self, cx: &mut Context<Self>) {
        if self.lightbox.take().is_some() {
            cx.notify();
        }
    }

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
        let library = models(cx).library.read(cx).snapshot.clone();
        let game = library.get(&shot.id).cloned();
        let title = game_title(&shot.id, &library);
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
        let vis_w: f32 = visible_size(window).width.into();
        let physical = ((vis_w * 0.85 * window.scale_factor()).ceil() as u32).max(1280);
        let picture = shot_picture(&shot, &library, physical, ObjectFit::Contain, true, cx);

        let c = UiColors::of(cx);
        let radius = cx.theme().radius_lg;
        let play_path = shot.path.clone();
        let play_overlay = shot.video.then(|| {
            abs_fill().flex().items_center().justify_center().child(
                dark_scrim_pill(0.74, 0.24)
                    .id("lightbox-play-clip-badge")
                    .keyboard_focusable(cx)
                    .gap_2()
                    .px_4()
                    .py_2p5()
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
                    .children(clip_dur.map(|l| mono_xs(l, gpui_kit::white().opacity(0.8), cx))),
            )
        });

        let nav_arrows: Vec<AnyElement> = if total > 1 {
            [
                (
                    true,
                    "lightbox-prev",
                    IconName::ChevronLeft,
                    "library.stats.previous",
                    -1isize,
                ),
                (
                    false,
                    "lightbox-next",
                    IconName::ChevronRight,
                    "library.stats.next",
                    1isize,
                ),
            ]
            .into_iter()
            .map(|(is_left, id, icon, key, step)| {
                div()
                    .absolute()
                    .map(|d| {
                        if is_left {
                            d.left(rems(0.75))
                        } else {
                            d.right(rems(0.75))
                        }
                    })
                    .top_0()
                    .bottom_0()
                    .flex()
                    .items_center()
                    .child(
                        stop_left(
                            dark_scrim_pill(0.64, 0.2)
                                .id(id)
                                .keyboard_focusable(cx)
                                .size_10()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(gpui_kit::black().opacity(0.84))),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.step_lightbox(step, cx);
                        }))
                        .child(Icon::new(icon).size_5())
                        .tooltip(text_tip(t(key))),
                    )
                    .into_any_element()
            })
            .collect()
        } else {
            Vec::new()
        };

        let (reveal_path, open_path, game_id) =
            (shot.path.clone(), shot.path.clone(), shot.id.clone());
        let (open_icon, open_key) = if shot.video {
            (IconName::Play, "library.stats.lightbox.play_clip")
        } else {
            (
                IconName::ExternalLink,
                "library.stats.lightbox.open_externally",
            )
        };
        let btn = |id, variant, icon, key, on_click: RowClickFn| {
            action_btn(id, variant, Some(icon), t(key), on_click)
        };
        let footer_actions = wrap_row(0.5)
            .child(btn(
                "lightbox-reveal",
                CapsuleBtnVariant::Ghost,
                IconName::FolderOpen,
                "library.stats.album.show_in_folder",
                Box::new(move |_, _, cx| {
                    cx.stop_propagation();
                    cx.reveal_path(&reveal_path);
                }),
            ))
            .child(btn(
                "lightbox-open-game",
                CapsuleBtnVariant::Ghost,
                IconName::Gamepad2,
                "library.stats.journal.open_game",
                Box::new(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.close_lightbox(cx);
                    navigate(Route::Game(game_id.clone()), cx);
                })),
            ))
            .child(btn(
                "lightbox-open-external",
                CapsuleBtnVariant::Outline,
                open_icon,
                open_key,
                Box::new(move |_, _, cx| {
                    cx.stop_propagation();
                    cx.open_with_system(&open_path);
                }),
            ))
            .child(btn(
                "lightbox-close",
                CapsuleBtnVariant::Ghost,
                IconName::X,
                "library.stats.lightbox.close",
                Box::new(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.close_lightbox(cx);
                })),
            ));

        let footer = between(
            row_mid(0.75)
                .flex_1()
                .min_w(rems(12.))
                .child(Pill::neutral(format!("{} / {total}", index + 1).into()).mono())
                .children(game.as_ref().map(|g| cover_thumb(g, 1.75, 4.)))
                .child(label_stack(
                    trunc(title).text_sm().font_semibold(),
                    Some(muted_xs(subtitle, cx).into_any_element()),
                )),
            footer_actions,
        )
        .flex_shrink_0()
        .flex_wrap()
        .gap_3()
        .px_4()
        .py_3()
        .border_t_1()
        .border_color(c.hairline);

        abs_fill()
            .id("memories-lightbox-scrim")
            .flex()
            .items_center()
            .justify_center()
            .p_8()
            .bg(gpui_kit::black().opacity(0.84))
            .on_click(cx.listener(|this, _, _, cx| this.close_lightbox(cx)))
            .child(
                stop_left(
                    glass_panel(radius, cx)
                        .id("memories-lightbox-card")
                        .flex()
                        .flex_col()
                        .w_full()
                        .max_w(rems(68.))
                        .h_full()
                        .max_h(rems(46.)),
                )
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(
                    flex_center()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .p_3()
                        .bg(gpui_kit::black().opacity(0.45))
                        .child(picture)
                        .children(play_overlay)
                        .children(nav_arrows),
                )
                .child(footer),
            )
            .into_any_element()
    }
}
