//! Popover panel and sidebar badge for the global downloads indicator.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Size, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement as _, Render, Styled as _, Subscription,
    Task, Window, div, rems,
};
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;
use irori_ui::{Route, backend, navigate};

use super::super::{open_add_download_dialog, when_done};
use super::{ActiveStoreIndicator, Indicator, follow, sync_tick};
use crate::common::cap_icon_btn;
use crate::format;

pub(super) fn summarize_running_stores(
    running: &[&irori_services::DownloadItem],
    progress_of: &impl Fn(&irori_core::GameId) -> Option<irori_core::InstallProgress>,
    speed_step: u64,
) -> (Vec<ActiveStoreIndicator>, u64, Option<u8>) {
    let mut rows = Vec::with_capacity(running.len().min(3));
    let mut speed_sum = 0u64;
    let (mut done_sum, mut total_sum) = (0u64, 0u64);
    let (mut pct_sum, mut pct_n) = (0.0f64, 0usize);
    for (ix, item) in running.iter().enumerate() {
        let p = progress_of(&item.id).or(item.progress);
        let speed = p.and_then(|v| v.download_speed).unwrap_or(0);
        speed_sum = speed_sum.saturating_add(speed);
        if let Some(p) = p {
            if let (Some(d), Some(t)) = (p.bytes_done, p.bytes_total.filter(|&t| t > 0)) {
                done_sum = done_sum.saturating_add(d.min(t));
                total_sum = total_sum.saturating_add(t);
            }
            if let Some(pct) = p.percent.filter(|v| v.is_finite()) {
                pct_sum += f64::from(pct.clamp(0.0, 100.0));
                pct_n += 1;
            }
        }
        if ix < 3 {
            rows.push(ActiveStoreIndicator {
                id: item.id.clone(),
                title: item.title.clone(),
                percent: p
                    .and_then(|v| v.percent)
                    .map(|v| v.clamp(0.0, 100.0).floor() as u8),
                speed: (speed > 0).then(|| (speed / speed_step).max(1) * speed_step),
            });
        }
    }
    let aggregate_pct = if running.len() >= 2 {
        if total_sum > 0 {
            Some(((done_sum as f64 / total_sum as f64) * 100.0).floor() as u8)
        } else if pct_n > 0 {
            Some((pct_sum / pct_n as f64).floor() as u8)
        } else {
            None
        }
    } else {
        rows.first().and_then(|r| r.percent)
    };
    (rows, speed_sum, aggregate_pct)
}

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

fn render_multi_store_rows(
    rows: &[ActiveStoreIndicator],
    mono_font: &gpui_kit::SharedString,
    c: &UiColors,
) -> AnyElement {
    v_flex()
        .gap_2p5()
        .children(rows.iter().map(|row| {
            let row_facts = [
                row.percent.map(|p| format!("{p}%")),
                row.speed
                    .filter(|&v| v > 0)
                    .map(|sp| format::rate(Some(sp))),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            let pause_id = row.id.clone();
            let key = row.id.key();
            v_flex()
                .gap_1()
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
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
                                        .child(row.title.clone()),
                                )
                                .when(!row_facts.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .text_xs()
                                            .font_family(mono_font.clone())
                                            .text_color(c.muted)
                                            .truncate()
                                            .child(row_facts),
                                    )
                                }),
                        )
                        .child(cap_icon_btn(
                            format!("panel-pause-{key}"),
                            Size::XSmall,
                            IconName::Pause,
                            t("manage.downloads.web.pause_one"),
                            move |_, _, cx| {
                                let id = pause_id.clone();
                                backend(cx).pause_download(&id);
                            },
                        )),
                )
                .child(irori_ui::motion::gliding_progress(
                    format!("panel-progress-{key}"),
                    row.percent.map(f32::from),
                ))
        }))
        .into_any_element()
}

impl Render for DownloadsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        sync_tick(&mut self.tick, self.state.countdown.is_some(), cx);
        let s = self.state.clone();
        let c = UiColors::of(cx);
        let mono_font = cx.theme().mono_font_family.clone();
        let facts = [
            s.percent.map(|p| format!("{p}%")),
            s.speed
                .filter(|v| !s.paused && *v > 0)
                .map(|speed| format::rate(Some(speed))),
            s.eta.filter(|v| !s.paused && *v > 0).map(|secs| {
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
        let (close_open, close_add, paused, pausable) =
            (self.close.clone(), self.close.clone(), s.paused, s.pausable);
        let countdown = s.countdown.map(|c| when_done::countdown_banner(&c, cx));
        let body: AnyElement = if s.active_stores.len() >= 2 && !paused {
            render_multi_store_rows(&s.active_stores, &mono_font, &c)
        } else {
            match &s.title {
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
                                if paused { c.muted } else { c.primary },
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
                                                .text_color(c.muted)
                                                .child(t("manage.downloads.summary.paused")),
                                        )
                                    })
                                    .when(!facts.is_empty() && !paused, |d| {
                                        d.child(
                                            div()
                                                .text_xs()
                                                .font_family(mono_font.clone())
                                                .text_color(c.muted)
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
                    .text_color(c.muted)
                    .child(t("manage.downloads.summary.idle"))
                    .into_any_element(),
            }
        };
        v_flex()
            .w(irori_ui::components::clamped_modal_width(23., window))
            .gap_3()
            .children(countdown)
            .child(body)
            .children(secondary.map(|line| div().text_xs().text_color(c.muted).child(line)))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .when(pausable, |row| {
                                row.child(CapsuleBtn {
                                    icon: Some(if paused {
                                        IconName::Play
                                    } else {
                                        IconName::Pause
                                    }),
                                    label: Some(if paused {
                                        t("manage.downloads.resume")
                                    } else {
                                        t("manage.downloads.pause")
                                    }),
                                    on_click: Some(Box::new(move |_, _, cx| {
                                        let b = backend(cx);
                                        if paused {
                                            b.resume_all_downloads();
                                        } else {
                                            b.pause_all_downloads();
                                        }
                                    })),
                                    ..CapsuleBtn::new(
                                        "title-downloads-pause".into(),
                                        if paused {
                                            CapsuleBtnVariant::Primary
                                        } else {
                                            CapsuleBtnVariant::Outline
                                        },
                                    )
                                })
                            })
                            .child(CapsuleBtn {
                                icon: Some(IconName::Plus),
                                on_click: Some(Box::new(move |_, window, cx| {
                                    close_add(cx);
                                    open_add_download_dialog(None, window, cx);
                                })),
                                ..CapsuleBtn::primary(
                                    "title-downloads-add",
                                    t("manage.downloads.pill.add"),
                                )
                            }),
                    )
                    .child(CapsuleBtn {
                        on_click: Some(Box::new(move |_, _, cx| {
                            close_open(cx);
                            navigate(Route::Downloads, cx);
                        })),
                        ..CapsuleBtn::ghost("title-downloads-open", t("manage.downloads.pill.open"))
                    }),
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
