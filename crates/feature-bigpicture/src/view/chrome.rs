//! The frame around every screen: the top bar (Back on a game's page, tabs
//! between the shoulder buttons, downloads, controller, clock and the button
//! that leaves Big Picture) and the bottom bar of button hints, drawn as the
//! buttons of the controller in hand (Xbox, PlayStation, Nintendo) or as keys
//! when there is none.

mod hints;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rems,
};
use irori_ui::components::BrandMark;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

pub(super) use super::glyphs::{active_kind, glyph};
use super::row_helpers::{bp_dot, bp_tint};
use super::{BigPictureView, Colors, PageView, Tab, clock_text};
use crate::gamepad::{self, BatteryExt as _, ControllerKindExt as _, GamepadInput};
use crate::layout::Metrics;

/// A hint: the buttons (one, or a pair such as LB RB) and what they do.
pub(super) type Hint = (Vec<GamepadInput>, SharedString);

impl BigPictureView {
    /// `(total_active, store_paused, all_paused)` across store and web queues.
    pub(super) fn downloads_pause_state(cx: &App) -> (usize, bool, bool) {
        let dl = models(cx).downloads.read(cx);
        let (queue, web) = (&dl.queue, &dl.web);
        let total = queue.active.len() + web.active.len();
        let store_paused = queue.paused
            || queue
                .current()
                .is_some_and(|c| c.state == irori_services::DownloadState::Paused);
        let web_paused = web.paused
            || (!web.active.is_empty()
                && web
                    .active
                    .iter()
                    .all(|w| w.state == irori_services::WebDownloadState::Paused));
        let all_paused = total > 0
            && (queue.active.is_empty() || store_paused)
            && (web.active.is_empty() || web_paused);
        (total, store_paused, all_paused)
    }

    pub(crate) fn downloads_summary(cx: &App) -> Option<SharedString> {
        let (dl_active, store_paused, all_paused) = Self::downloads_pause_state(cx);
        let m = models(cx);
        let dl = m.downloads.read(cx);
        let local_active = dl.local_tasks.active.len();
        let total_active = dl_active + local_active;
        if total_active == 0 {
            return None;
        }
        if all_paused && local_active == 0 {
            return Some(t_args(
                "bigpicture.downloads.paused",
                &[("count", total_active.to_string().as_str())],
            ));
        }
        let (queue, web) = (&dl.queue, &dl.web);
        let store_current = queue.current();
        let web_running = (!web.paused)
            .then(|| {
                web.active.iter().find(|w| w.state.is_busy()).or_else(|| {
                    web.active
                        .iter()
                        .find(|w| w.state != irori_services::WebDownloadState::Paused)
                })
            })
            .flatten();
        let local_current = dl.local_tasks.current();
        let waiting = total_active.saturating_sub(1);
        let (title, pct) = if let Some(cur) = store_current.filter(|_| !store_paused) {
            let pct = m
                .statuses
                .read(cx)
                .get(&cur.id)
                .and_then(|s| s.progress)
                .and_then(|p| p.percent)
                .map(|p| format!("{p:.0}"));
            (cur.title.clone(), pct)
        } else if let Some(w) = web_running {
            (
                w.title.clone(),
                w.progress_percent().map(|p| format!("{p:.0}")),
            )
        } else if let Some(lt) = local_current {
            (lt.title.clone(), lt.percent.map(|p| p.to_string()))
        } else {
            let title = store_current
                .map(|c| c.title.clone())
                .or_else(|| web.active.first().map(|w| w.title.clone()))?;
            (title, None)
        };
        let count = waiting.to_string();
        let (k_q, k_pq) = if waiting == 1 {
            (
                "bigpicture.downloads.queued_one",
                "bigpicture.downloads.progress_queued_one",
            )
        } else {
            (
                "bigpicture.downloads.queued_other",
                "bigpicture.downloads.progress_queued_other",
            )
        };
        Some(match (pct, waiting) {
            (None, 0) => SharedString::from(title),
            (Some(p), 0) => t_args(
                "bigpicture.downloads.progress",
                &[("title", title.as_str()), ("percent", p.as_str())],
            ),
            (None, _) => t_args(k_q, &[("title", title.as_str()), ("count", count.as_str())]),
            (Some(p), _) => t_args(
                k_pq,
                &[
                    ("title", title.as_str()),
                    ("percent", p.as_str()),
                    ("count", count.as_str()),
                ],
            ),
        })
    }

    fn render_tab(&self, tab: Tab, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        let current = self.tab == tab;
        v_flex()
            .id(match tab {
                Tab::Home => "bp-tab-home",
                Tab::Library => "bp-tab-library",
            })
            .role(Role::Tab)
            .aria_selected(current)
            .flex_shrink_0()
            .px_2p5()
            .py_1()
            .gap_1()
            .items_center()
            .justify_center()
            .rounded_md()
            .cursor_pointer()
            .text_lg()
            .map(|d| {
                if current {
                    d.font_bold().text_color(c.foreground)
                } else {
                    d.font_semibold()
                        .text_color(c.foreground.opacity(0.66))
                        .hover(|s| s.text_color(c.foreground))
                }
            })
            .child(tab.label())
            .child(div().w(rems(1.5)).h(px(3.)).rounded_full().bg(if current {
                c.primary
            } else {
                gpui_kit::transparent_black()
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.page = None;
                this.set_tab(tab, cx);
                this.focus.focus(window, cx);
            }))
            .into_any_element()
    }

    pub(super) fn render_top_bar(
        &self,
        c: Colors,
        metrics: Metrics,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let kind = active_kind(cx);
        let controller = gamepad::model(cx).and_then(|p| p.read(cx).primary().cloned());
        let capsule_bg = if irori_ui::theme::reduce_transparency(cx) {
            c.popover
        } else {
            bp_tint(c.background, c, 0.58, 0.78)
        };
        let capsule_border = bp_tint(c.foreground, c, 0.10, 0.12);
        let backend = irori_ui::backend(cx);
        let running = backend.running_games();
        let offline = !backend.is_online() || backend.working_offline();

        let media_pill = self.render_top_media_pill(c, capsule_bg, capsule_border, cx);

        let top_pill = |id: &'static str,
                        aria: SharedString,
                        (h, bg, border, fg): (
            f32,
            gpui_kit::Hsla,
            gpui_kit::Hsla,
            gpui_kit::Hsla,
        )| {
            h_flex()
                .id(id)
                .role(Role::Button)
                .aria_label(aria)
                .flex_shrink_0()
                .h(rems(h))
                .items_center()
                .rounded_full()
                .bg(bg)
                .border_1()
                .border_color(border)
                .cursor_pointer()
                .text_sm()
                .text_color(fg)
        };

        let running_pill = (!running.is_empty()).then(|| {
            let (count, first) = (running.len(), running[0].clone());
            let label: SharedString = if count == 1 {
                self.game_title_or_id(&first).into()
            } else {
                t_args(
                    "bigpicture.top.running_count",
                    &[("count", count.to_string().as_str())],
                )
            };
            top_pill(
                "bp-running-pill",
                label.clone(),
                (
                    2.3,
                    bp_tint(c.green, c, 0.22, 0.16),
                    c.green.opacity(0.72),
                    c.foreground,
                ),
            )
            .max_w(rems(16.0))
            .px_3()
            .gap_2()
            .font_bold()
            .hover(|s| s.bg(c.green.opacity(0.32)))
            .child(bp_dot(0.5, c.green))
            .child(div().min_w_0().truncate().child(label))
            .on_click(cx.listener(move |this, _, window, cx| {
                if count == 1 {
                    this.resume_running_game(first.clone(), window, cx);
                } else {
                    this.open_menu(cx);
                }
                this.focus.focus(window, cx);
            }))
        });

        let menu_pill = h_flex()
            .id("bp-brand-menu")
            .role(Role::Button)
            .aria_label(t("bigpicture.menu.title"))
            .flex_shrink_0()
            .h(rems(2.6))
            .px_1p5()
            .gap_2p5()
            .items_center()
            .rounded_lg()
            .cursor_pointer()
            .hover(|s| s.bg(c.foreground.opacity(0.08)))
            .child(BrandMark::new(rems(1.85)))
            .child(div().text_lg().font_bold().child("Irori"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_menu(cx);
                this.focus.focus(window, cx);
            }));

        let crumbs: Vec<(SharedString, bool, bool)> = self
            .page
            .as_ref()
            .map(|p| {
                let sub_label: Option<SharedString> = match p.view {
                    PageView::Hero => None,
                    PageView::Options => Some(t("bigpicture.page.options")),
                    PageView::Achievements => Some(t("bigpicture.page.tab.achievements")),
                    PageView::News => Some(t("bigpicture.news.title")),
                };
                let mut out = vec![(self.tab.label(), false, false)];
                if let Some(g) = self.page_game(cx) {
                    out.push((
                        SharedString::from(g.title.clone()),
                        sub_label.is_none(),
                        true,
                    ));
                }
                if let Some(sub) = sub_label {
                    out.push((sub, true, false));
                }
                out
            })
            .unwrap_or_default();

        h_flex()
            .w_full()
            .flex_shrink_0()
            .h(rems(metrics.top_bar))
            .px(rems(metrics.gutter))
            .gap_3()
            .items_center()
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_2p5()
                    .items_center()
                    .child(menu_pill)
                    .when(self.page.is_some(), |d| {
                        d.child(
                            Button::new("bp-page-back")
                                .ghost()
                                .large()
                                .flex_shrink_0()
                                .icon(IconName::ArrowLeft)
                                .label(t("bigpicture.hint.back"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.overlay = None;
                                    this.picker = None;
                                    let cur_view = this.page.as_ref().map(|p| p.view);
                                    if cur_view == Some(PageView::Options) {
                                        this.options_try_exit(cx);
                                    } else if let Some(p) = this.page.as_mut()
                                        && p.view != PageView::Hero
                                    {
                                        p.view = PageView::Hero;
                                    } else {
                                        this.page = None;
                                        this.perf_studio = None;
                                    }
                                    this.after_focus_change(cx);
                                    this.focus.focus(window, cx);
                                })),
                        )
                        .children(crumbs.into_iter().flat_map(|(label, active, clamp)| {
                            let sep = div()
                                .text_sm()
                                .text_color(c.muted_foreground.opacity(0.6))
                                .child("/")
                                .into_any_element();
                            let seg = div()
                                .when(clamp, |d| d.max_w(rems(16.0)).truncate())
                                .text_base()
                                .font_semibold()
                                .text_color(if active {
                                    c.foreground
                                } else {
                                    c.muted_foreground
                                })
                                .child(label)
                                .into_any_element();
                            [sep, seg]
                        }))
                    })
                    .when_some(running_pill, |d, pill| d.child(pill)),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .justify_start()
                    .gap_2()
                    .items_center()
                    .when(self.page.is_none(), |d| {
                        d.child(
                            h_flex()
                                .id("bp-tabs")
                                .role(Role::TabList)
                                .flex_shrink_0()
                                .h(rems(2.6))
                                .px_1()
                                .gap_2()
                                .items_center()
                                .child(div().px_1().child(glyph(
                                    GamepadInput::PrevPage,
                                    kind,
                                    c,
                                    cx,
                                )))
                                .children(Tab::ALL.map(|tab| self.render_tab(tab, c, cx)))
                                .child(div().px_1().child(glyph(
                                    GamepadInput::NextPage,
                                    kind,
                                    c,
                                    cx,
                                ))),
                        )
                    }),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .justify_end()
                    .gap_4()
                    .items_center()
                    .text_base()
                    .when(offline, |d| {
                        let label = t("bigpicture.status.offline");
                        d.child(
                            top_pill(
                                "bp-offline-pill",
                                label.clone(),
                                (2.1, c.danger.opacity(0.18), c.danger.opacity(0.5), c.danger),
                            )
                            .px_2p5()
                            .gap_1p5()
                            .font_semibold()
                            .child(Icon::new(IconName::WifiOff).small())
                            .child(label)
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.toggle_offline_mode(cx);
                                    this.focus.focus(window, cx);
                                },
                            )),
                        )
                    })
                    .when_some(media_pill, |d, pill| d.child(pill))
                    .when_some(Self::downloads_summary(cx), |d, s| {
                        d.child(
                            h_flex()
                                .id("bp-downloads")
                                .role(Role::Status)
                                .max_w(rems(13.0))
                                .min_w_0()
                                .gap_2()
                                .cursor_pointer()
                                .text_color(c.muted_foreground)
                                .hover(|s| s.text_color(c.foreground))
                                .child(Icon::new(IconName::Download))
                                .child(div().min_w_0().truncate().child(s))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_menu(cx);
                                    this.focus.focus(window, cx);
                                })),
                        )
                    })
                    .when_some(self.render_output_control(c, cx), |d, c| d.child(c))
                    .when_some(
                        controller.filter(|i| i.battery.label().is_some()),
                        |d, info| {
                            let battery_icon = match info.battery {
                                gamepad::Battery::Charging(_) => Some(IconName::BatteryCharging),
                                gamepad::Battery::Full => Some(IconName::BatteryFull),
                                b if b.is_low() => Some(IconName::BatteryLow),
                                gamepad::Battery::Discharging(_) => Some(IconName::BatteryMedium),
                                _ => None,
                            };
                            let (name, battery) =
                                (info.kind.label(), info.battery.label().unwrap_or_default());
                            let aria = t_args(
                                "bigpicture.controller.connected_battery",
                                &[("controller", name.as_str()), ("battery", battery.as_str())],
                            );
                            let fg = if info.battery.is_low() {
                                c.danger
                            } else {
                                c.muted_foreground
                            };
                            d.child(
                                h_flex()
                                    .id("bp-controller")
                                    .role(Role::Status)
                                    .aria_label(aria)
                                    .flex_shrink_0()
                                    .gap_2()
                                    .text_color(fg)
                                    .child(Icon::new(IconName::Gamepad2))
                                    .when_some(battery_icon, |d, icon| d.child(Icon::new(icon)))
                                    .child(battery),
                            )
                        },
                    )
                    .child({
                        let clock = clock_text();
                        div()
                            .id("bp-clock")
                            .role(Role::Timer)
                            .aria_label(clock.clone())
                            .flex_shrink_0()
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_xl()
                            .font_semibold()
                            .child(clock)
                    }),
            )
    }
}
