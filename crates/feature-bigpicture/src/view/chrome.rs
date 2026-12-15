//! The frame around every screen: the top bar (Back on a game's page, tabs
//! between the shoulder buttons, downloads, controller, clock and the button
//! that leaves Big Picture) and the bottom bar of button hints, drawn as the
//! buttons of the controller in hand (Xbox, PlayStation, Nintendo) or as keys
//! when there is none.

mod hints;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_ui::components::BrandMark;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

pub(super) use super::glyphs::{active_kind, glyph};
use super::{BigPictureView, Colors, PageView, Tab, clock_text};
use crate::gamepad::{self, GamepadInput};
use crate::layout::Metrics;

/// A hint: the buttons (one, or a pair such as LB RB) and what they do.
pub(super) type Hint = (Vec<GamepadInput>, SharedString);

impl BigPictureView {
    pub(crate) fn downloads_summary(cx: &App) -> Option<SharedString> {
        let m = models(cx);
        let dl = m.downloads.read(cx);
        let queue = &dl.queue;
        let web = &dl.web;
        let total_active = queue.active.len() + web.active.len();
        if total_active == 0 {
            return None;
        }
        let store_current = queue.current();
        let store_paused = queue.paused
            || store_current.is_some_and(|c| c.state == irori_services::DownloadState::Paused);
        let store_running = store_current.filter(|_| !store_paused);
        let web_all_paused = web.paused
            || (!web.active.is_empty()
                && web
                    .active
                    .iter()
                    .all(|w| w.state == irori_services::WebDownloadState::Paused));
        let all_paused = match (!queue.active.is_empty(), !web.active.is_empty()) {
            (true, true) => store_paused && web_all_paused,
            (true, false) => store_paused,
            (false, true) => web_all_paused,
            (false, false) => false,
        };
        if all_paused {
            return Some(t_args(
                "bigpicture.downloads.paused",
                &[("count", total_active.to_string().as_str())],
            ));
        }
        let web_running = (!web_all_paused)
            .then(|| {
                web.active.iter().find(|w| w.state.is_busy()).or_else(|| {
                    web.active
                        .iter()
                        .find(|w| w.state != irori_services::WebDownloadState::Paused)
                })
            })
            .flatten();
        let waiting = total_active.saturating_sub(1);
        let (title, pct) = if let Some(current) = store_running {
            let pct = m
                .statuses
                .read(cx)
                .get(&current.id)
                .and_then(|s| s.progress)
                .and_then(|p| p.percent)
                .map(|p| format!("{p:.0}"));
            (current.title.clone(), pct)
        } else if let Some(w) = web_running {
            let pct = w.progress_percent().map(|p| format!("{p:.0}"));
            (w.title.clone(), pct)
        } else if let Some(current) = store_current {
            (current.title.clone(), None)
        } else {
            let w = web.active.first()?;
            (w.title.clone(), None)
        };
        let count = waiting.to_string();
        Some(match (pct, waiting) {
            (None, 0) => SharedString::from(title),
            (Some(p), 0) => t_args(
                "bigpicture.downloads.progress",
                &[("title", title.as_str()), ("percent", p.as_str())],
            ),
            (None, n) => t_args(
                if n == 1 {
                    "bigpicture.downloads.queued_one"
                } else {
                    "bigpicture.downloads.queued_other"
                },
                &[("title", title.as_str()), ("count", count.as_str())],
            ),
            (Some(p), n) => t_args(
                if n == 1 {
                    "bigpicture.downloads.progress_queued_one"
                } else {
                    "bigpicture.downloads.progress_queued_other"
                },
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
        let is_dark = c.background.l < 0.5;
        h_flex()
            .id(match tab {
                Tab::Home => "bp-tab-home",
                Tab::Library => "bp-tab-library",
            })
            .role(Role::Tab)
            .aria_selected(current)
            .flex_shrink_0()
            .h(rems(2.0))
            .px_4()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .cursor_pointer()
            .text_base()
            .map(|d| {
                if current {
                    d.bg(c.primary.opacity(if is_dark { 0.20 } else { 0.16 }))
                        .border_color(c.primary.opacity(0.55))
                        .font_bold()
                        .text_color(c.foreground)
                } else {
                    d.border_color(gpui_kit::transparent_black())
                        .font_semibold()
                        .text_color(c.foreground.opacity(0.68))
                        .hover(|s| s.bg(c.foreground.opacity(0.08)).text_color(c.foreground))
                }
            })
            .child(tab.label())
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
        let is_dark = c.background.l < 0.5;
        let capsule_bg = if irori_ui::theme::reduce_transparency(cx) {
            c.popover
        } else {
            c.background.opacity(if is_dark { 0.58 } else { 0.78 })
        };
        let capsule_border = c.foreground.opacity(if is_dark { 0.10 } else { 0.12 });
        let backend = irori_ui::backend(cx);
        let running = backend.running_games();
        let offline = !backend.is_online() || backend.working_offline();

        let media_pill = self.render_top_media_pill(c, capsule_bg, capsule_border, cx);

        let running_pill = (!running.is_empty()).then(|| {
            let count = running.len();
            let first = running[0].clone();
            let label: SharedString = if count == 1 {
                self.find_game(&first)
                    .map(|g| g.title.clone().into())
                    .unwrap_or_else(|| first.app_name.to_string().into())
            } else {
                t_args(
                    "bigpicture.top.running_count",
                    &[("count", count.to_string().as_str())],
                )
            };
            h_flex()
                .id("bp-running-pill")
                .role(Role::Button)
                .aria_label(label.clone())
                .flex_shrink_0()
                .h(rems(2.3))
                .max_w(rems(16.0))
                .px_3()
                .gap_2()
                .items_center()
                .rounded_full()
                .bg(c.green.opacity(if is_dark { 0.22 } else { 0.16 }))
                .border_1()
                .border_color(c.green.opacity(0.72))
                .cursor_pointer()
                .text_sm()
                .font_bold()
                .text_color(c.foreground)
                .hover(|s| s.bg(c.green.opacity(0.32)))
                .child(
                    div()
                        .w(rems(0.5))
                        .h(rems(0.5))
                        .rounded_full()
                        .flex_shrink_0()
                        .bg(c.green),
                )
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
            .h(rems(2.4))
            .px_3()
            .gap_2()
            .items_center()
            .rounded_full()
            .bg(capsule_bg)
            .border_1()
            .border_color(capsule_border)
            .cursor_pointer()
            .hover(|s| s.bg(c.foreground.opacity(0.10)))
            .child(BrandMark::new(rems(1.4)))
            .child(div().text_sm().font_bold().child("Irori"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_menu(cx);
                this.focus.focus(window, cx);
            }));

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
                    .when_some(self.page.as_ref().map(|p| p.view), |d, view| {
                        let page_title = self
                            .page_game(cx)
                            .map(|g| SharedString::from(g.title.clone()));
                        let sub_label: Option<SharedString> = match view {
                            PageView::Hero => None,
                            PageView::Options => Some(t("bigpicture.page.options")),
                            PageView::Achievements => Some(t("bigpicture.page.tab.achievements")),
                            PageView::News => Some(t("bigpicture.news.title")),
                        };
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
                        .child(
                            div()
                                .text_sm()
                                .text_color(c.muted_foreground.opacity(0.6))
                                .child("/"),
                        )
                        .child(
                            div()
                                .text_base()
                                .font_semibold()
                                .text_color(c.muted_foreground)
                                .child(self.tab.label()),
                        )
                        .when_some(page_title, |row, title| {
                            row.child(
                                div()
                                    .text_sm()
                                    .text_color(c.muted_foreground.opacity(0.6))
                                    .child("/"),
                            )
                            .child(
                                div()
                                    .max_w(rems(16.0))
                                    .truncate()
                                    .text_base()
                                    .font_semibold()
                                    .text_color(if sub_label.is_some() {
                                        c.muted_foreground
                                    } else {
                                        c.foreground
                                    })
                                    .child(title),
                            )
                        })
                        .when_some(sub_label, |row, sub| {
                            row.child(
                                div()
                                    .text_sm()
                                    .text_color(c.muted_foreground.opacity(0.6))
                                    .child("/"),
                            )
                            .child(
                                div()
                                    .text_base()
                                    .font_semibold()
                                    .text_color(c.foreground)
                                    .child(sub),
                            )
                        })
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
                                .h(rems(2.5))
                                .px_2()
                                .gap_1p5()
                                .items_center()
                                .rounded_full()
                                .bg(capsule_bg)
                                .border_1()
                                .border_color(capsule_border)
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
                        d.child(
                            h_flex()
                                .id("bp-offline-pill")
                                .role(Role::Button)
                                .aria_label(t("bigpicture.status.offline"))
                                .flex_shrink_0()
                                .h(rems(2.1))
                                .px_2p5()
                                .gap_1p5()
                                .items_center()
                                .rounded_full()
                                .bg(c.danger.opacity(0.18))
                                .border_1()
                                .border_color(c.danger.opacity(0.5))
                                .cursor_pointer()
                                .text_sm()
                                .font_semibold()
                                .text_color(c.danger)
                                .child(Icon::new(IconName::WifiOff).small())
                                .child(t("bigpicture.status.offline"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.toggle_offline_mode(cx);
                                    this.focus.focus(window, cx);
                                })),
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
                    .when_some(self.render_output_control(c, cx), |d, control| {
                        d.child(control)
                    })
                    .when_some(
                        controller.filter(|info| info.battery.label().is_some()),
                        |d, info| {
                            let battery_icon = match info.battery {
                                gamepad::Battery::Charging(_) => Some(IconName::BatteryCharging),
                                gamepad::Battery::Full => Some(IconName::BatteryFull),
                                b if b.is_low() => Some(IconName::BatteryLow),
                                gamepad::Battery::Discharging(_) => Some(IconName::BatteryMedium),
                                _ => None,
                            };
                            let name = info.kind.label();
                            let battery = info.battery.label().unwrap_or_default();
                            let aria = t_args(
                                "bigpicture.controller.connected_battery",
                                &[("controller", name.as_str()), ("battery", battery.as_str())],
                            );
                            let low = info.battery.is_low();
                            d.child(
                                h_flex()
                                    .id("bp-controller")
                                    .role(Role::Status)
                                    .aria_label(aria)
                                    .flex_shrink_0()
                                    .gap_2()
                                    .text_color(if low { c.danger } else { c.muted_foreground })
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
