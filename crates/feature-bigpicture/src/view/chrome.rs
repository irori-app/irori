//! The frame around every screen: the top bar (Back on a game's page, tabs
//! between the shoulder buttons, downloads, controller, clock and the button
//! that leaves Big Picture) and the bottom bar of button hints, drawn as the
//! buttons of the controller in hand (Xbox, PlayStation, Nintendo) or as keys
//! when there is none.

mod hints;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_services::screenscraper::RomMedia as _;
use irori_ui::components::{BrandMark, RowClickFn};
use irori_ui::i18n::{t, t_args};

pub(super) use super::glyphs::{active_kind, glyph};
use super::row_helpers::{bp_dot, bp_tint};
use super::{BigPictureView, Colors, HomeFocus, PageView, Tab, clock_text, uses_shelf_rail};
use crate::layout::Metrics;
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::quick_types::QuickTab;
use irori_ui_bigpicture::tab_rail::top;

/// A hint: the buttons (one, or a pair such as LB RB) and what they do.
pub(super) type Hint = (Vec<GamepadInput>, SharedString);

impl BigPictureView {
    /// `(total_active, store_paused, all_paused)` across store and web queues.
    pub(super) fn downloads_pause_state(cx: &App) -> (usize, bool, bool) {
        irori_ui_bigpicture::overlay_state::downloads_pause_state(cx)
    }

    pub(crate) fn downloads_summary(cx: &App) -> Option<SharedString> {
        if let Some(status) = irori_ui_bigpicture::overlay_state::downloads_summary(cx) {
            return Some(status);
        }
        let b = irori_ui::backend(cx);
        let p = b.screenscraper_progress();
        if p.active {
            return Some(if p.paused && !b.running_games().is_empty() {
                t("manage.setup.media.paused")
            } else {
                t_args(
                    "manage.setup.media.progress",
                    &[
                        ("done", &p.done.to_string()),
                        ("total", &p.total.to_string()),
                    ],
                )
            });
        }
        let n = b.media_review().0;
        if n > 0 {
            return Some(
                format!("ScreenScraper · {} ({n})", t("manage.rom_sources.review")).into(),
            );
        }
        None
    }

    fn toggle_offline_mode(&self, cx: &mut Context<Self>) {
        let b = irori_ui::backend(cx);
        b.set_working_offline(!b.working_offline());
        cx.notify();
    }

    fn top_bar_crumbs(&self, compact_hero_tabs: bool, cx: &App) -> Vec<(SharedString, bool, bool)> {
        self.page
            .as_ref()
            .map(|p| {
                let sub_label: Option<SharedString> = match p.view {
                    PageView::Hero => None,
                    PageView::Options => Some(t("bigpicture.page.options")),
                };
                let mut out = Vec::new();
                if !compact_hero_tabs {
                    out.push((self.tab.label(), false, false));
                }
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
            .unwrap_or_default()
    }

    /// Reaching the header keeps the grid (including each shelf's column)
    /// intact. A layout with a shelf rail visits that rail first.
    pub(super) fn focus_above_home(&mut self, cx: &mut Context<Self>) {
        if self.home_focus == HomeFocus::Games && self.has_home_rail() {
            self.home_focus = HomeFocus::ShelfBar;
        } else if self.tab == Tab::Home && irori_ui::hooks::friends_hub_available(cx) {
            self.home_focus = HomeFocus::Friends;
        } else {
            return;
        }
        cx.notify();
    }

    fn has_home_rail(&self) -> bool {
        uses_shelf_rail(self.look.layout()) && self.rows.len() > 1
    }

    pub(super) fn friends_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match input {
            GamepadInput::Confirm | GamepadInput::Alt => self.open_home_friends(window, cx),
            GamepadInput::Down | GamepadInput::Back => {
                self.home_focus = if self.has_home_rail() {
                    HomeFocus::ShelfBar
                } else {
                    HomeFocus::Games
                };
                cx.notify();
            }
            _ => {}
        }
    }

    fn open_home_friends(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.home_focus = HomeFocus::Friends;
        self.focus.focus(window, cx);
        cx.notify();
        window.defer(cx, irori_ui::hooks::open_friends_hub);
    }

    fn render_top_bar_center(
        &self,
        hero_top_tabs: Option<AnyElement>,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let navigation = self.page.is_none().then(|| top::Navigation {
            selected: self.tab,
            tabs: Tab::ALL.map(|tab| {
                let on_click: RowClickFn = Box::new(cx.listener(move |this, _, window, cx| {
                    this.page = None;
                    this.set_tab(tab, cx);
                    this.focus.focus(window, cx);
                }));
                (tab, on_click)
            }),
            friends: (self.tab == Tab::Home
                && self.welcome.is_none()
                && irori_ui::hooks::friends_hub_available(cx))
            .then(|| {
                let on_click: RowClickFn =
                    Box::new(cx.listener(|this, _, w, cx| this.open_home_friends(w, cx)));
                (
                    self.home_focus == HomeFocus::Friends && self.overlay.is_none(),
                    on_click,
                )
            }),
        });
        top::navigation(navigation, hero_top_tabs, c, cx)
    }

    pub(super) fn render_top_bar(
        &self,
        c: Colors,
        metrics: Metrics,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let capsule_bg = if irori_ui::theme::reduce_transparency(cx) {
            c.popover
        } else {
            bp_tint(c.background, c, 0.58, 0.78)
        };
        let capsule_border = bp_tint(c.foreground, c, 0.10, 0.12);
        let backend = irori_ui::backend(cx);
        let running = backend.running_games();
        let offline = !backend.is_online() || backend.working_offline();

        let media_pill = irori_ui_bigpicture::media::render_top_media_pill(
            c,
            capsule_bg,
            capsule_border,
            Box::new(cx.listener(|this, _, window, cx| {
                this.open_quick_access(QuickTab::Audio, cx);
                this.focus.focus(window, cx);
            })),
            cx,
        );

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

        let hero_top_tabs = (metrics.width >= super::page::NARROW_BELOW
            && !self.show_log
            && self.page.as_ref().is_some_and(|p| p.view == PageView::Hero))
        .then(|| self.render_hero_tab_bar(true, c, cx))
        .flatten();
        let has_hero_top_tabs = hero_top_tabs.is_some();
        let crumbs = self.top_bar_crumbs(has_hero_top_tabs, cx);
        let title_clamp = if has_hero_top_tabs { 13.0 } else { 16.0 };

        h_flex()
            .id("bp-top-bar")
            .debug_selector(|| "bp-top-bar".into())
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
                                    if let Some(t) = this.tuning.as_ref() {
                                        t.clear_picker(cx);
                                    }
                                    let cur_view = this.page.as_ref().map(|p| p.view);
                                    if cur_view == Some(PageView::Options) {
                                        this.options_try_exit(cx);
                                    } else if let Some(p) = this.page.as_mut()
                                        && p.view != PageView::Hero
                                    {
                                        p.view = PageView::Hero;
                                    } else {
                                        this.page = None;
                                        if let Some(t) = this.tuning.as_ref() {
                                            t.clear_perf_studio(cx);
                                        }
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
                                .when(clamp, |d| d.max_w(rems(title_clamp)).truncate())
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
            .child(self.render_top_bar_center(hero_top_tabs, c, cx))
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
                    .when_some(top::controller_status(c, cx), |d, status| d.child(status))
                    .child(top::clock(clock_text(), cx)),
            )
    }
}
