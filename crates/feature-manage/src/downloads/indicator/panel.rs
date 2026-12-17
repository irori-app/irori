//! Popover panel and sidebar badge for the global downloads indicator.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, IntoElement, ParentElement as _, Render, Styled as _, Subscription, Task, Window,
    div, rems,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, backend, navigate};

use super::super::{open_add_download_dialog, when_done};
use super::{Indicator, follow, sync_tick};
use crate::format;

/// The pill's panel: the current download with its progress and rate, how
/// many wait, pause or resume, and the downloads page.
pub struct DownloadsPanel {
    state: Indicator,
    tick: Option<Task<()>>,
    close: Rc<dyn Fn(&mut App)>,
    _subscriptions: Vec<Subscription>,
}

impl DownloadsPanel {
    pub(super) fn new(close: Rc<dyn Fn(&mut App)>, cx: &mut Context<Self>) -> Self {
        Self {
            state: Indicator::now(cx),
            tick: None,
            close,
            _subscriptions: follow(cx, |this: &mut Self| &mut this.state),
        }
    }
}

impl Render for DownloadsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        sync_tick(&mut self.tick, self.state.countdown.is_some(), cx);
        let s = self.state.clone();
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let primary = theme.primary;
        let mono_font = theme.mono_font_family.clone();
        let facts = [
            s.percent.map(|p| format!("{p}%")),
            s.speed.map(|speed| format::rate(Some(speed))),
            s.eta.map(|secs| {
                t_args(
                    "manage.downloads.pill.left",
                    &[("time", &format::eta(Some(secs)))],
                )
                .to_string()
            }),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        let secondary = s.secondary_summary();
        let (close_open, close_add, paused, active) = (
            self.close.clone(),
            self.close.clone(),
            s.paused,
            s.is_active(),
        );
        let countdown = s.countdown.map(|c| when_done::countdown_banner(&c, cx));
        v_flex()
            .w(rems(21.))
            .gap_3()
            .children(countdown)
            .child(match &s.title {
                Some(title) => v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2p5()
                            .child(irori_ui::surface::icon_halo(
                                if paused {
                                    IconName::Pause
                                } else {
                                    IconName::Download
                                },
                                if paused { muted } else { primary },
                                rems(1.75),
                                cx,
                            ))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .truncate()
                                            .child(title.clone()),
                                    )
                                    .when(paused, |d| {
                                        d.child(
                                            div()
                                                .text_xs()
                                                .text_color(muted)
                                                .child(t("manage.downloads.summary.paused")),
                                        )
                                    })
                                    .when(!facts.is_empty() && !paused, |d| {
                                        d.child(
                                            div()
                                                .text_xs()
                                                .font_family(mono_font.clone())
                                                .text_color(muted)
                                                .truncate()
                                                .child(facts),
                                        )
                                    }),
                            ),
                    )
                    .when(!paused, |d| {
                        d.child(irori_ui::motion::gliding_progress(
                            "title-downloads-progress",
                            s.percent.map(f32::from),
                        ))
                    })
                    .into_any_element(),
                None => div()
                    .text_sm()
                    .text_color(muted)
                    .child(t("manage.downloads.summary.idle"))
                    .into_any_element(),
            })
            .children(secondary.map(|line| div().text_xs().text_color(muted).child(line)))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .when(active, |row| {
                                row.child(
                                    Button::new("title-downloads-pause")
                                        .small()
                                        .rounded_full()
                                        .when(paused, |b| b.primary())
                                        .when(!paused, |b| b.outline())
                                        .icon(if paused {
                                            IconName::Play
                                        } else {
                                            IconName::Pause
                                        })
                                        .label(if paused {
                                            t("manage.downloads.resume")
                                        } else {
                                            t("manage.downloads.pause")
                                        })
                                        .on_click(move |_, _, cx| {
                                            let b = backend(cx);
                                            if paused {
                                                b.resume_all_downloads();
                                            } else {
                                                b.pause_all_downloads();
                                            }
                                        }),
                                )
                            })
                            .child(
                                Button::new("title-downloads-add")
                                    .small()
                                    .primary()
                                    .rounded_full()
                                    .icon(IconName::Plus)
                                    .label(t("manage.downloads.pill.add"))
                                    .on_click(move |_, window, cx| {
                                        close_add(cx);
                                        open_add_download_dialog(None, window, cx);
                                    }),
                            ),
                    )
                    .child(
                        Button::new("title-downloads-open")
                            .small()
                            .ghost()
                            .rounded_full()
                            .label(t("manage.downloads.pill.open"))
                            .on_click(move |_, _, cx| {
                                close_open(cx);
                                navigate(Route::Downloads, cx);
                            }),
                    ),
            )
    }
}

/// The sidebar's Downloads badge: the running download's percent, else how
/// many downloads are queued, else pending game and component updates when idle.
pub struct DownloadsBadge {
    pub(super) state: Indicator,
    _subscriptions: Vec<Subscription>,
}

impl DownloadsBadge {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            state: Indicator::now(cx),
            _subscriptions: follow(cx, |this: &mut Self| &mut this.state),
        }
    }
}

impl Render for DownloadsBadge {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div().children(self.state.badge().map(|text| {
            div()
                .text_xs()
                .font_bold()
                .px_1p5()
                .rounded_full()
                .bg(theme.primary)
                .text_color(theme.primary_foreground)
                .child(text)
        }))
    }
}
