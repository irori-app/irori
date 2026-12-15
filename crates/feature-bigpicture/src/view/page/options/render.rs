//! Main content list and split-pane renderer for `PageView::Options`.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_core::GameInfo;
use irori_ui::i18n::t;

use super::super::{OPTIONS_MAX_W, PageLayout};
use crate::gamepad::GamepadInput;
use crate::layout::Metrics;
use crate::model::GameState;
use crate::view::glyphs::{active_kind, glyph};
use crate::view::perf_studio::PerfRow;
use crate::view::{BigPictureView, Colors, OptionsFocus, OptionsTab};

/// Interactive row inside `PageView::Options`.
use super::{ControlDisplay, OptionItem};

fn render_switch(on: bool, c: Colors) -> AnyElement {
    let track_bg = if on {
        c.primary
    } else {
        c.foreground.opacity(0.16)
    };
    let label_color = if on { c.primary } else { c.muted_foreground };
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap_2()
        .child(
            div()
                .text_xs()
                .font_bold()
                .text_color(label_color)
                .child(if on { "ON" } else { "OFF" }),
        )
        .child(
            h_flex()
                .w(rems(2.55))
                .h(rems(1.35))
                .p(px(3.0))
                .rounded_full()
                .bg(track_bg)
                .items_center()
                .map(|d| {
                    if on {
                        d.justify_end()
                    } else {
                        d.justify_start()
                    }
                })
                .child(
                    div()
                        .size(rems(0.95))
                        .rounded_full()
                        .bg(gpui_kit::white())
                        .shadow_sm(),
                ),
        )
        .into_any_element()
}

impl BigPictureView {
    pub(crate) fn render_options_view(
        &self,
        game: &Arc<GameInfo>,
        state: GameState,
        c: Colors,
        m: Metrics,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(page) = self.page.as_ref() else {
            return div().into_any_element();
        };
        let is_dark = c.background.l < 0.5;
        let reduce_t = irori_ui::theme::reduce_transparency(cx);
        let rail_bg = if reduce_t {
            c.popover
        } else {
            c.background.opacity(if is_dark { 0.72 } else { 0.90 })
        };
        let row_bg = if reduce_t {
            c.popover
        } else {
            c.popover.opacity(if is_dark { 0.64 } else { 0.88 })
        };

        let active_tab = page.opt_tab;
        let focus = page.opt_focus;
        let active_overlay = self.overlay.is_some();
        let snap = self.perf_snapshot(cx);
        let ludusavi_missing = page.extras.ludusavi_installed == Some(false);
        let override_count = irori_ui::backend(cx)
            .settings
            .cached_overrides(&game.id())
            .map_or(0, |o| o.0.len());

        // Left rail nav item builder.
        let left_rail = self.render_options_rail(
            game,
            c,
            active_tab,
            focus,
            active_overlay,
            &snap,
            ludusavi_missing,
            override_count,
            is_dark,
            rail_bg,
            cx,
        );
        let items = self.options_items(game, state, active_tab, cx);
        let active_ix = page.opt_ix.min(items.len().saturating_sub(1));
        let content_focused = !active_overlay && focus == OptionsFocus::Content;

        // Keep exactly 1 direct child per `OptionItem` so `page.opt_scroll.scroll_to_item(page.opt_ix)`
        // always maps 1:1 to every navigable row, even with section headings or banners above it.
        let ludusavi_banner: Option<AnyElement> =
            (active_tab == OptionsTab::Saves && ludusavi_missing).then(|| {
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .p_3p5()
                    .gap_3()
                    .items_center()
                    .rounded(rems(0.85))
                    .bg(c.danger.opacity(0.12))
                    .border_1()
                    .border_color(c.danger.opacity(0.38))
                    .child(
                        Icon::new(IconName::TriangleAlert)
                            .flex_shrink_0()
                            .text_color(c.danger),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_bold()
                                    .text_color(c.foreground)
                                    .child(t("bigpicture.options.ludusavi_missing_title")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(c.muted_foreground)
                                    .child(t("bigpicture.options.ludusavi_missing_desc")),
                            ),
                    )
                    .into_any_element()
            });

        let mut list_children: Vec<AnyElement> = Vec::with_capacity(items.len());
        let mut pending_banner = ludusavi_banner;
        let item_count = items.len();

        for (ix, item) in items.iter().enumerate() {
            let prev = ix.checked_sub(1).and_then(|p| items.get(p));
            let rv = self.describe_option_row(item, prev, game, state, active_tab, cx);
            let section_el = rv.section.map(|sec| {
                div()
                    .px_1()
                    .pt(if ix == 0 { rems(0.1) } else { rems(0.65) })
                    .pb_0p5()
                    .text_xs()
                    .font_bold()
                    .text_color(c.primary.opacity(0.85))
                    .child(SharedString::from(sec.to_uppercase()))
                    .into_any_element()
            });
            let focused = content_focused && ix == active_ix;
            let is_danger = matches!(rv.control, ControlDisplay::Action { danger: true, .. });
            let click_item = item.clone();
            let click_game = game.clone();

            let right_control: AnyElement = match rv.control {
                ControlDisplay::Switch(on) => render_switch(on, c),
                ControlDisplay::DisabledSwitch { on, reason } => h_flex()
                    .items_center()
                    .gap_2()
                    .child(div().text_xs().text_color(c.muted_foreground).child(reason))
                    .child(div().opacity(0.45).child(render_switch(on, c)))
                    .into_any_element(),
                ControlDisplay::ModalLink(badge_text) => h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .px_2p5()
                            .py_1()
                            .rounded_full()
                            .bg(c.primary.opacity(0.14))
                            .border_1()
                            .border_color(if focused {
                                c.primary.opacity(0.55)
                            } else {
                                c.primary.opacity(0.30)
                            })
                            .text_xs()
                            .font_semibold()
                            .text_color(c.primary)
                            .child(badge_text),
                    )
                    .child(
                        Icon::new(IconName::ChevronRight)
                            .small()
                            .flex_shrink_0()
                            .text_color(if focused {
                                c.primary
                            } else {
                                c.muted_foreground
                            }),
                    )
                    .into_any_element(),
                ControlDisplay::Picker { label: val, fill } => h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .when_some(fill, |d, pct| {
                        let frac = pct.clamp(0.0, 1.0);
                        d.child(
                            div()
                                .w(rems(5.2))
                                .h(px(6.0))
                                .rounded_full()
                                .bg(c.foreground.opacity(if is_dark { 0.14 } else { 0.12 }))
                                .child(
                                    div()
                                        .w(rems(5.2 * frac))
                                        .h_full()
                                        .rounded_full()
                                        .bg(c.primary),
                                ),
                        )
                    })
                    .child(
                        h_flex()
                            .px_3()
                            .py_1()
                            .gap_1p5()
                            .items_center()
                            .rounded(rems(0.55))
                            .bg(c.foreground.opacity(0.10))
                            .border_1()
                            .border_color(if focused {
                                c.primary.opacity(0.55)
                            } else {
                                c.foreground.opacity(0.14)
                            })
                            .text_sm()
                            .font_semibold()
                            .text_color(c.foreground)
                            .child(val)
                            .child(
                                Icon::new(IconName::ChevronDown)
                                    .xsmall()
                                    .text_color(c.muted_foreground),
                            ),
                    )
                    .into_any_element(),
                ControlDisplay::Action {
                    danger,
                    busy,
                    badge,
                } => {
                    if busy {
                        Spinner::new().into_any_element()
                    } else if let Some((badge_label, installed)) = badge {
                        h_flex()
                            .flex_shrink_0()
                            .px_3()
                            .py_1()
                            .gap_1p5()
                            .items_center()
                            .rounded_full()
                            .border_1()
                            .text_xs()
                            .font_bold()
                            .map(|d| {
                                if installed {
                                    d.bg(c.green.opacity(0.16))
                                        .border_color(c.green.opacity(0.45))
                                        .text_color(c.green)
                                        .child(
                                            Icon::new(IconName::Check).xsmall().text_color(c.green),
                                        )
                                } else {
                                    d.bg(c.primary.opacity(0.18))
                                        .border_color(c.primary.opacity(0.50))
                                        .text_color(c.primary)
                                        .child(
                                            Icon::new(IconName::Download)
                                                .xsmall()
                                                .text_color(c.primary),
                                        )
                                }
                            })
                            .child(badge_label)
                            .into_any_element()
                    } else {
                        Icon::new(IconName::ChevronRight)
                            .small()
                            .flex_shrink_0()
                            .text_color(if danger {
                                c.danger
                            } else if focused {
                                c.primary
                            } else {
                                c.muted_foreground
                            })
                            .into_any_element()
                    }
                }
            };

            let row_el = h_flex()
                .id(("bp-opt-row", ix))
                .role(Role::MenuItem)
                .aria_selected(focused)
                .w_full()
                .flex_shrink_0()
                .min_w_0()
                .px_4()
                .py_3()
                .gap_3p5()
                .items_center()
                .rounded(rems(0.85))
                .border_2()
                .cursor_pointer()
                .map(|d| {
                    if is_danger {
                        if focused {
                            d.bg(c.danger.opacity(0.22))
                                .border_color(c.danger)
                                .shadow_lg()
                        } else {
                            d.bg(c.danger.opacity(0.10))
                                .border_color(c.danger.opacity(0.32))
                                .hover(|s| s.bg(c.danger.opacity(0.18)))
                        }
                    } else if focused {
                        d.bg(c.primary.opacity(if is_dark { 0.16 } else { 0.14 }))
                            .border_color(c.primary)
                            .shadow_lg()
                    } else {
                        d.bg(row_bg)
                            .border_color(c.foreground.opacity(0.10))
                            .hover(|s| s.bg(c.foreground.opacity(0.08)))
                    }
                })
                .child(
                    Icon::new(rv.icon)
                        .small()
                        .flex_shrink_0()
                        .text_color(if is_danger {
                            c.danger
                        } else if focused {
                            c.primary
                        } else {
                            c.muted_foreground
                        }),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            h_flex()
                                .min_w_0()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_base()
                                        .font_bold()
                                        .text_color(if is_danger { c.danger } else { c.foreground })
                                        .truncate()
                                        .child(rv.title),
                                )
                                .when_some(
                                    matches!(item, OptionItem::Perf(PerfRow::FpsLimit))
                                        .then(|| {
                                            if cfg!(target_os = "linux")
                                                && snap.gamescope.is_enabled()
                                            {
                                                Some((
                                                    t("bigpicture.perf.fps_next_launch_badge"),
                                                    false,
                                                ))
                                            } else if cfg!(target_os = "linux")
                                                && crate::view::perf_studio::has_mangohud_bin()
                                            {
                                                Some((t("bigpicture.perf.fps_live_badge"), true))
                                            } else {
                                                None
                                            }
                                        })
                                        .flatten(),
                                    |h, (tag_label, is_live)| {
                                        let accent = if is_live { c.green } else { c.primary };
                                        h.child(
                                            h_flex()
                                                .flex_shrink_0()
                                                .items_center()
                                                .gap_1()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(accent.opacity(0.16))
                                                .border_1()
                                                .border_color(accent.opacity(0.45))
                                                .text_xs()
                                                .font_bold()
                                                .text_color(if is_live {
                                                    c.green
                                                } else {
                                                    c.foreground.opacity(0.9)
                                                })
                                                .when(is_live, |p| {
                                                    p.child(
                                                        div()
                                                            .size_1p5()
                                                            .rounded_full()
                                                            .flex_shrink_0()
                                                            .bg(c.green),
                                                    )
                                                })
                                                .child(tag_label),
                                        )
                                    },
                                ),
                        )
                        .when_some(rv.subtitle, |v, sub| {
                            v.child(
                                div()
                                    .text_xs()
                                    .text_color(c.muted_foreground)
                                    .line_clamp(2)
                                    .child(sub),
                            )
                        }),
                )
                .child(right_control)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(p) = this.page.as_mut() {
                        p.opt_focus = OptionsFocus::Content;
                        p.opt_ix = ix;
                    }
                    this.activate_option_item(click_item.clone(), &click_game, window, cx);
                    this.focus.focus(window, cx);
                }))
                .into_any_element();

            let is_last = ix + 1 == item_count;
            let banner_for_row = if ix == 0 { pending_banner.take() } else { None };
            let child_el = if banner_for_row.is_some() || section_el.is_some() || is_last {
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .gap_2()
                    .when(is_last, |d| d.pb_8())
                    .when_some(banner_for_row, |d, b| d.child(b))
                    .when_some(section_el, |d, s| d.child(s))
                    .child(row_el)
                    .into_any_element()
            } else {
                row_el
            };

            list_children.push(child_el);
        }

        let kind = active_kind(cx);
        let (restart_banner, steam_banner, active_stack_bar, conflicts_banner, perf_status_banner) =
            self.render_options_banners(game, state, active_tab, &snap, c, row_bg, cx);
        let pane_header = h_flex()
            .w_full()
            .flex_shrink_0()
            .items_center()
            .gap_3()
            .pb_1()
            .child(
                div()
                    .text_2xl()
                    .font_extrabold()
                    .text_color(c.foreground)
                    .child(active_tab.label()),
            )
            .child(
                div()
                    .px_2p5()
                    .py_0p5()
                    .rounded(rems(0.45))
                    .bg(c.primary.opacity(0.16))
                    .border_1()
                    .border_color(c.primary.opacity(0.40))
                    .text_xs()
                    .font_bold()
                    .text_color(c.primary)
                    .child(SharedString::from(active_tab.category_tag().to_uppercase())),
            )
            .when(active_tab.is_perf(), |d| {
                d.child(div().flex_1()).child(
                    h_flex()
                        .id("bp-opt-reset-tab")
                        .role(Role::Button)
                        .aria_label(t("bigpicture.perf.reset"))
                        .flex_shrink_0()
                        .px_2p5()
                        .py_1()
                        .gap_1p5()
                        .items_center()
                        .rounded_full()
                        .bg(c.foreground.opacity(0.08))
                        .border_1()
                        .border_color(c.foreground.opacity(0.14))
                        .cursor_pointer()
                        .hover(|s| s.bg(c.foreground.opacity(0.15)))
                        .text_xs()
                        .font_semibold()
                        .text_color(c.foreground.opacity(0.88))
                        .child(glyph(GamepadInput::Alt, kind, c, cx))
                        .child(t("bigpicture.perf.reset"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.reset_options_perf_tab(active_tab, cx);
                            this.focus.focus(window, cx);
                        })),
                )
            });

        let content_pane = v_flex()
            .flex_1()
            .min_w_0()
            .max_w(rems(72.0))
            .h_full()
            .min_h_0()
            .gap_2()
            .child(pane_header)
            .when_some(active_stack_bar, |d, bar| d.child(bar))
            .when_some(restart_banner, |d, banner| d.child(banner))
            .when_some(steam_banner, |d, banner| d.child(banner))
            .when_some(conflicts_banner, |d, banner| d.child(banner))
            .when_some(perf_status_banner, |d, banner| d.child(banner))
            .child(
                v_flex()
                    .id("bp-opt-scroll")
                    .track_scroll(&page.opt_scroll)
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .gap_2()
                    .pr_1()
                    .children(list_children),
            );

        match PageLayout::of(m.width) {
            PageLayout::Wide => v_flex()
                .flex_1()
                .min_h_0()
                .size_full()
                .px(rems(m.gutter))
                .py_3()
                .child(
                    h_flex()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .max_w(rems(OPTIONS_MAX_W))
                        .mx_auto()
                        .gap_6()
                        .items_stretch()
                        .child(left_rail)
                        .child(content_pane),
                )
                .into_any_element(),
            PageLayout::Narrow => {
                let top_tabs = h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .flex_wrap()
                    .gap_1p5()
                    .p_2()
                    .rounded(rems(0.85))
                    .bg(rail_bg)
                    .border_1()
                    .border_color(c.foreground.opacity(0.10))
                    .children(OptionsTab::ALL.into_iter().map(|tab| {
                        let active = tab == active_tab;
                        h_flex()
                            .id(SharedString::from(format!("bp-opt-narrow-{tab:?}")))
                            .px_2p5()
                            .py_1()
                            .gap_1p5()
                            .items_center()
                            .rounded_full()
                            .cursor_pointer()
                            .text_xs()
                            .font_bold()
                            .map(|d| {
                                if active {
                                    d.bg(c.primary).text_color(c.primary_foreground)
                                } else {
                                    d.bg(c.foreground.opacity(0.06))
                                        .text_color(c.muted_foreground)
                                }
                            })
                            .child(Icon::new(tab.icon()).xsmall())
                            .child(tab.label())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.set_options_tab(tab, cx);
                                this.focus.focus(window, cx);
                            }))
                    }));
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .size_full()
                    .px(rems(m.gutter))
                    .py_2()
                    .gap_3()
                    .child(top_tabs)
                    .child(content_pane)
                    .into_any_element()
            }
        }
    }
}
