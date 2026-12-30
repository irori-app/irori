//! The top bar: brand or Back on the left, tabs in the middle, status on the
//! right. [`irori_ui_bigpicture::top_bar`] decides what shows in full, as an
//! icon or in a second row, from the measured width of each piece.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    linear_color_stop, linear_gradient, rems,
};
use irori_core::GameId;
use irori_ui::components::BrandMark;
use irori_ui::gamepad::{self, GamepadInput};
use irori_ui::i18n::{t, t_args};
use irori_ui_bigpicture::gamepad_ext::{BatteryExt as _, ControllerKindExt as _};
use irori_ui_bigpicture::media;
use irori_ui_bigpicture::quick_types::QuickTab;
use irori_ui_bigpicture::top_bar::{
    BarText, DOWNLOADS_MAX, GROUP_GAP, ITEM_H, MEDIA_MAX, OUTPUT_MAX, PIECE_GAP, READING_GAP,
    RUNNING_MAX, TAB_PAD, TopBarNeeds, TopBarPlan, badge_width, tab_strip, top_pill, top_tab,
};

use super::super::sound::{Outputs, output_name};
use super::super::{BigPictureView, Colors, Tab, clock_text};
use super::{active_kind, bp_dot, bp_tint, glyph};
use crate::layout::Metrics;

/// What the bar shows this frame, before it is known what fits.
struct BarContent {
    /// The open page's title.
    title: Option<SharedString>,
    running: Option<(SharedString, usize, GameId)>,
    offline: bool,
    downloads: Option<SharedString>,
    controller: Option<gamepad::ControllerInfo>,
    clock: SharedString,
}

impl BigPictureView {
    fn top_bar_content(&self, cx: &App) -> BarContent {
        let backend = irori_ui::backend(cx);
        let running = backend.running_games();
        BarContent {
            title: self.page.as_ref().map(|_| {
                self.page_game(cx)
                    .map(|g| SharedString::from(g.title.clone()))
                    .unwrap_or_else(|| t("bigpicture.hint.back"))
            }),
            running: running.first().map(|first| {
                let label = if running.len() == 1 {
                    self.game_title_or_id(first).into()
                } else {
                    t_args(
                        "bigpicture.top.running_count",
                        &[("count", running.len().to_string().as_str())],
                    )
                };
                (label, running.len(), first.clone())
            }),
            offline: !backend.is_online() || backend.working_offline(),
            downloads: Self::downloads_summary(cx),
            controller: gamepad::model(cx)
                .and_then(|p| p.read(cx).primary().cloned())
                .filter(|i| i.battery.label().is_some()),
            clock: clock_text(),
        }
    }

    fn top_bar_plan(
        &self,
        content: &BarContent,
        m: Metrics,
        window: &Window,
        cx: &App,
    ) -> TopBarPlan {
        let text = BarText {
            window,
            family: self.look.theme().font.family(&cx.theme().mono_font_family),
        };
        let mono = BarText {
            window,
            family: cx.theme().mono_font_family.clone(),
        };
        let (bold, semi) = (FontWeight::BOLD, FontWeight::SEMIBOLD);
        // A piece with text: `extra` is its padding, icons and gaps.
        let piece = |label: Option<&SharedString>, size: f32, extra: f32, max: f32| {
            label.map_or(0.0, |l| (text.width(l, size, bold) + extra).min(max))
        };
        let page_tabs = self.hero_tabs_shown(cx);
        let tabs = match &page_tabs {
            Some(tabs) => tabs.clone(),
            None if self.page.is_none() => Tab::ALL.iter().map(|t| (t.label(), None)).collect(),
            None => Vec::new(),
        };
        let output = match &self.outputs {
            Outputs::Ready(list) if !list.is_empty() => Some(output_name(&self.outputs)),
            _ => None,
        };
        let battery = content
            .controller
            .as_ref()
            .and_then(|i| i.battery.label())
            .map(SharedString::from);
        TopBarNeeds {
            width: m.width - 2.0 * m.gutter,
            wordmark: text.width(&"Irori".into(), 1.125, bold) + 0.625,
            title: piece(content.title.as_ref(), 1.0, 0.1, f32::MAX),
            tabs: tabs
                .iter()
                .map(|(label, _)| text.width(label, 1.0, bold) + TAB_PAD + 0.15)
                .sum(),
            badges: tabs
                .iter()
                .filter_map(|(_, badge)| badge.as_ref())
                .map(|b| badge_width(&text, b))
                .sum(),
            tab_count: tabs.len(),
            tabs_may_drop: page_tabs.is_some(),
            running: piece(
                content.running.as_ref().map(|r| &r.0),
                0.875,
                2.7,
                RUNNING_MAX,
            ),
            offline: piece(
                content
                    .offline
                    .then(|| t("bigpicture.status.offline"))
                    .as_ref(),
                0.875,
                3.4,
                f32::MAX,
            ),
            media: piece(media::top_media_label(cx).as_ref(), 0.875, 4.7, MEDIA_MAX),
            // Progress changes all the time: its full room is kept, so the
            // bar never rearranges while a download runs.
            downloads: if content.downloads.is_some() {
                DOWNLOADS_MAX
            } else {
                0.0
            },
            output: piece(output.as_ref(), 0.875, 1.75, OUTPUT_MAX),
            battery: piece(battery.as_ref(), 0.875, 3.6, f32::MAX),
            clock: mono.width(&content.clock, 1.125, semi) + 0.1,
        }
        .plan()
    }

    fn render_home_tabs(&self, plan: &TopBarPlan, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        let kind = active_kind(cx);
        let cap = |input, cx: &App| plan.glyphs.then(|| glyph(input, kind, c, cx));
        let tabs = Tab::ALL
            .map(|tab| {
                let id = match tab {
                    Tab::Home => "bp-tab-home",
                    Tab::Library => "bp-tab-library",
                };
                top_tab(id, tab.label(), None, (self.tab == tab, false), c)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.page = None;
                        this.set_tab(tab, cx);
                        this.focus.focus(window, cx);
                    }))
                    .into_any_element()
            })
            .into();
        tab_strip(
            "bp-tabs",
            cap(GamepadInput::PrevPage, cx),
            tabs,
            cap(GamepadInput::NextPage, cx),
        )
    }

    /// Closes the page. Options has its own frame, without this bar.
    fn top_bar_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.overlay = None;
        if let Some(t) = self.tuning.as_ref() {
            t.clear_picker(cx);
        }
        self.page = None;
        if let Some(t) = self.tuning.as_ref() {
            t.clear_perf_studio(cx);
        }
        self.after_focus_change(cx);
        self.focus.focus(window, cx);
    }

    fn render_top_left(
        &self,
        content: &BarContent,
        plan: &TopBarPlan,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let brand = h_flex()
            .id("bp-brand-menu")
            .role(Role::Button)
            .aria_label(t("bigpicture.menu.title"))
            .flex_shrink_0()
            .h(rems(ITEM_H))
            .px_1p5()
            .gap_2p5()
            .items_center()
            .rounded_lg()
            .cursor_pointer()
            .hover(|s| s.bg(c.foreground.opacity(0.08)))
            .child(BrandMark::new(rems(1.85)))
            .when(plan.wordmark, |d| {
                d.child(div().text_lg().font_bold().child("Irori"))
            })
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_menu(cx);
                this.focus.focus(window, cx);
            }));
        let back = content.title.clone().map(|title| {
            h_flex()
                .id("bp-page-back")
                .role(Role::Button)
                .aria_label(t("bigpicture.hint.back"))
                .flex_shrink_0()
                .h(rems(ITEM_H))
                .px_2()
                .gap_2()
                .items_center()
                .rounded_lg()
                .cursor_pointer()
                .text_base()
                .font_bold()
                .hover(|s| s.bg(c.foreground.opacity(0.08)))
                .child(Icon::new(IconName::ArrowLeft).flex_shrink_0())
                .when(plan.title > 0.0, |d| {
                    d.child(div().max_w(rems(plan.title)).truncate().child(title))
                })
                .on_click(cx.listener(|this, _, window, cx| this.top_bar_back(window, cx)))
        });
        let running = content.running.clone().map(|(label, count, first)| {
            top_pill(
                "bp-running-pill",
                label.clone(),
                (
                    bp_tint(c.green, c, 0.22, 0.16),
                    c.green.opacity(0.72),
                    c.foreground,
                ),
            )
            .max_w(rems(RUNNING_MAX))
            .font_bold()
            .hover(|s| s.bg(c.green.opacity(0.32)))
            .child(bp_dot(0.5, c.green))
            .map(|d| {
                if plan.running_label {
                    d.child(div().min_w_0().truncate().child(label))
                } else {
                    d.child(Icon::new(IconName::Play).small())
                }
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if count == 1 {
                    this.resume_running_game(first.clone(), window, cx);
                } else {
                    this.open_menu(cx);
                }
                this.focus.focus(window, cx);
            }))
        });
        h_flex()
            .id("bp-top-left")
            .debug_selector(|| "bp-top-left".into())
            .flex_shrink_0()
            .gap(rems(PIECE_GAP))
            .items_center()
            .child(brand)
            .children(back)
            .children(running)
            .into_any_element()
    }

    /// Downloads, sound output, controller battery and clock, on one frosted
    /// capsule that stays legible over any artwork.
    fn render_top_readings(
        &self,
        content: &BarContent,
        plan: &TopBarPlan,
        (bg, border): (gpui_kit::Hsla, gpui_kit::Hsla),
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let downloads = content.downloads.clone().map(|label| {
            h_flex()
                .id("bp-downloads")
                .role(Role::Status)
                .aria_label(label.clone())
                .flex_shrink_0()
                .max_w(rems(DOWNLOADS_MAX))
                .gap_2()
                .cursor_pointer()
                .hover(|s| s.text_color(c.foreground))
                .child(
                    Icon::new(IconName::Download)
                        .flex_shrink_0()
                        .text_color(c.primary),
                )
                .when(plan.downloads_label, |d| {
                    d.child(div().min_w_0().truncate().child(label))
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_menu(cx);
                    this.focus.focus(window, cx);
                }))
        });
        let output = plan
            .output
            .then(|| self.render_output_control(plan.output_label, c, cx))
            .flatten();
        let controller = content.controller.as_ref().map(|info| {
            let battery_icon = match info.battery {
                gamepad::Battery::Charging(_) => Some(IconName::BatteryCharging),
                gamepad::Battery::Full => Some(IconName::BatteryFull),
                b if b.is_low() => Some(IconName::BatteryLow),
                gamepad::Battery::Discharging(_) => Some(IconName::BatteryMedium),
                _ => None,
            };
            let (name, battery) = (info.kind.label(), info.battery.label().unwrap_or_default());
            h_flex()
                .id("bp-controller")
                .role(Role::Status)
                .aria_label(t_args(
                    "bigpicture.controller.connected_battery",
                    &[("controller", name.as_str()), ("battery", battery.as_str())],
                ))
                .flex_shrink_0()
                .gap_2()
                .when(info.battery.is_low(), |d| d.text_color(c.danger))
                .when(plan.battery_controller || battery_icon.is_none(), |d| {
                    d.child(Icon::new(IconName::Gamepad2))
                })
                .when_some(battery_icon, |d, icon| d.child(Icon::new(icon)))
                .child(battery)
        });
        h_flex()
            .id("bp-top-readings")
            .flex_shrink_0()
            .h(rems(ITEM_H))
            .px_3p5()
            .gap(rems(READING_GAP))
            .items_center()
            .rounded_full()
            .bg(bg)
            .border_1()
            .border_color(border)
            .text_sm()
            .text_color(c.foreground.opacity(0.78))
            .children(downloads)
            .children(output)
            .children(controller)
            .child(
                div()
                    .id("bp-clock")
                    .debug_selector(|| "bp-clock".into())
                    .role(Role::Timer)
                    .aria_label(content.clock.clone())
                    .flex_shrink_0()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_lg()
                    .font_semibold()
                    .text_color(c.foreground)
                    .child(content.clock.clone()),
            )
            .into_any_element()
    }

    fn render_top_right(
        &self,
        content: &BarContent,
        plan: &TopBarPlan,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let capsule_bg = if irori_ui::theme::reduce_transparency(cx) {
            c.popover
        } else {
            bp_tint(c.background, c, 0.58, 0.78)
        };
        let capsule_border = bp_tint(c.foreground, c, 0.10, 0.12);
        let open_audio = cx.listener(|this, _, window, cx| {
            this.open_quick_access(QuickTab::Audio, cx);
            this.focus.focus(window, cx);
        });
        let media_pill = plan
            .media
            .then(|| {
                media::render_top_media_pill(
                    c,
                    capsule_bg,
                    capsule_border,
                    plan.media_label,
                    Box::new(open_audio),
                    cx,
                )
            })
            .flatten();
        let offline = content.offline.then(|| {
            let label = t("bigpicture.status.offline");
            top_pill(
                "bp-offline-pill",
                label.clone(),
                (c.danger.opacity(0.18), c.danger.opacity(0.5), c.danger),
            )
            .font_semibold()
            .child(Icon::new(IconName::WifiOff).small())
            .when(plan.offline_label, |d| d.child(label))
            .on_click(cx.listener(|this, _, window, cx| {
                this.toggle_offline_mode(cx);
                this.focus.focus(window, cx);
            }))
        });
        h_flex()
            .id("bp-top-right")
            .debug_selector(|| "bp-top-right".into())
            .flex_shrink_0()
            .gap(rems(PIECE_GAP))
            .items_center()
            .children(offline)
            .children(media_pill)
            .child(self.render_top_readings(content, plan, (capsule_bg, capsule_border), c, cx))
            .into_any_element()
    }

    pub(in crate::view) fn render_top_bar(
        &self,
        c: Colors,
        metrics: Metrics,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let content = self.top_bar_content(cx);
        let plan = self.top_bar_plan(&content, metrics, window, cx);
        let tabs = if self.page.is_none() {
            Some(self.render_home_tabs(&plan, c, cx))
        } else {
            self.render_hero_tab_bar(&plan, c, cx)
        };
        let (inline, below) = if plan.tabs_below {
            (None, tabs)
        } else {
            (tabs, None)
        };
        let side = |d: gpui_kit::Div| d.when(plan.centred, |d| d.flex_1().w_0());
        v_flex()
            .w_full()
            .flex_shrink_0()
            // Keeps the bar's text legible over bright artwork.
            .bg(linear_gradient(
                180.,
                linear_color_stop(c.background.opacity(0.72), 0.),
                linear_color_stop(c.background.opacity(0.), 1.),
            ))
            .child(
                h_flex()
                    .id("bp-top-bar")
                    .debug_selector(|| "bp-top-bar".into())
                    .w_full()
                    .h(rems(metrics.top_bar))
                    .px(rems(metrics.gutter))
                    .gap(rems(GROUP_GAP))
                    .items_center()
                    .child(side(h_flex()).child(self.render_top_left(&content, &plan, c, cx)))
                    .child(
                        h_flex()
                            .when(!plan.centred, |d| d.flex_1())
                            .min_w_0()
                            .justify_center()
                            .children(inline),
                    )
                    .child(
                        side(h_flex())
                            .justify_end()
                            .child(self.render_top_right(&content, &plan, c, cx)),
                    ),
            )
            .children(below.map(|tabs| {
                h_flex()
                    .id("bp-hero-tab-row")
                    .w_full()
                    .px(rems(metrics.gutter))
                    .pb_1()
                    .justify_center()
                    .child(tabs)
            }))
    }
}
