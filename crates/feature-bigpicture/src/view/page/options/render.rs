//! Main content list and split-pane renderer for `PageView::Options`.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::GameInfo;
use irori_ui::i18n::t;

use super::super::OPTIONS_MAX_W;
use super::super::preview::{rail_bg as page_rail_bg, split_subview};
use super::rail::OptionsRailArgs;
use super::{ControlDisplay, OptionItem};
use crate::layout::Metrics;
use crate::model::GameState;
use crate::view::glyphs::{active_kind, glyph};
use crate::view::row_helpers::{bp_dot, bp_h_box, bp_muted_xs, bp_trunc};
use crate::view::tab_rail::{
    bp_bordered_pill, bp_header_pill_btn, bp_modal_surface, bp_section_cap, bp_status_banner,
    bp_stepper_control, bp_toggle_switch,
};
use crate::view::{BigPictureView, Colors, OptionsFocus, OptionsTab};
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::types::{PerfRow, PerfScope, PerfSnapshot};

fn render_option_control(control: ControlDisplay, focused: bool, c: Colors) -> AnyElement {
    match control {
        ControlDisplay::Switch(on) => bp_toggle_switch(on, true, c),
        ControlDisplay::DisabledSwitch { on, reason } => h_flex()
            .items_center()
            .gap_2()
            .child(bp_muted_xs(reason, c))
            .child(div().opacity(0.45).child(bp_toggle_switch(on, true, c)))
            .into_any_element(),
        ControlDisplay::ModalLink(badge_text) => h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .child(bp_bordered_pill(
                badge_text,
                c.primary,
                0.14,
                if focused { 0.55 } else { 0.30 },
            ))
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
        ControlDisplay::Picker { label: val, fill } => {
            bp_stepper_control(val, fill.map(|pct| (5.2, pct)), focused, c)
        }
        ControlDisplay::Action {
            danger,
            busy,
            badge,
        } => {
            if busy {
                Spinner::new().into_any_element()
            } else if let Some((badge_label, installed)) = badge {
                let (tone, icon, bg_a, bd_a) = if installed {
                    (c.green, IconName::Check, 0.16, 0.45)
                } else {
                    (c.primary, IconName::Download, 0.18, 0.50)
                };
                bp_h_box(999.0, tone.opacity(bg_a), tone.opacity(bd_a))
                    .w_auto()
                    .flex_shrink_0()
                    .px_3()
                    .py_1()
                    .gap_1p5()
                    .text_xs()
                    .font_bold()
                    .text_color(tone)
                    .child(Icon::new(icon).xsmall().text_color(tone))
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
    }
}

fn options_pending_banner(
    active_tab: OptionsTab,
    ludusavi_missing: bool,
    c: Colors,
) -> Option<AnyElement> {
    if active_tab == OptionsTab::Saves && ludusavi_missing {
        Some(
            bp_status_banner(
                IconName::TriangleAlert,
                c.danger,
                t("bigpicture.options.ludusavi_missing_title"),
                Some(t("bigpicture.options.ludusavi_missing_desc")),
                c,
            )
            .into_any_element(),
        )
    } else if active_tab == OptionsTab::Controller && irori_core::platform::in_steam_gamepad_ui() {
        Some(
            bp_status_banner(
                IconName::Gamepad2,
                c.primary,
                t("bigpicture.options.steam_input_notice_title"),
                Some(t("bigpicture.options.steam_input_notice_desc")),
                c,
            )
            .into_any_element(),
        )
    } else {
        None
    }
}

impl BigPictureView {
    fn render_option_row_item(
        &self,
        (ix, item, prev, item_count): (usize, &OptionItem, Option<&OptionItem>, usize),
        (game, state, active_tab, snap): (&Arc<GameInfo>, GameState, OptionsTab, &PerfSnapshot),
        (focused, is_dark, c, row_bg): (bool, bool, Colors, gpui_kit::Hsla),
        banner_for_row: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rv = self.describe_option_row(item, prev, game, state, active_tab, cx);
        let section_el = rv.section.map(|sec| {
            bp_section_cap(sec, c.primary.opacity(0.85))
                .px_1()
                .pt(if ix == 0 { rems(0.1) } else { rems(0.65) })
                .pb_0p5()
                .into_any_element()
        });
        let is_danger = matches!(rv.control, ControlDisplay::Action { danger: true, .. });
        let (click_item, click_game) = (item.clone(), game.clone());
        let fps_badge = matches!(item, OptionItem::Perf(PerfRow::FpsLimit)).then(|| {
            if cfg!(target_os = "linux") && snap.gamescope.is_enabled() {
                Some((t("bigpicture.perf.fps_next_launch_badge"), false))
            } else if cfg!(target_os = "linux")
                && self.tuning.as_ref().is_some_and(|t| t.has_mangohud_bin())
            {
                Some((t("bigpicture.perf.fps_live_badge"), true))
            } else {
                None
            }
        });
        let (bg, bd, hover_bg) = match (is_danger, focused) {
            (true, true) => (c.danger.opacity(0.22), c.danger, None),
            (true, false) => (
                c.danger.opacity(0.10),
                c.danger.opacity(0.32),
                Some(c.danger.opacity(0.18)),
            ),
            (false, true) => (
                c.primary.opacity(if is_dark { 0.16 } else { 0.14 }),
                c.primary,
                None,
            ),
            (false, false) => (
                row_bg,
                c.foreground.opacity(0.10),
                Some(c.foreground.opacity(0.08)),
            ),
        };
        let row_el = bp_h_box(0.85, bg, bd)
            .id(("bp-opt-row", ix))
            .role(Role::MenuItem)
            .aria_selected(focused)
            .flex_shrink_0()
            .min_w_0()
            .px_4()
            .py_3()
            .gap_3p5()
            .border_2()
            .cursor_pointer()
            .when(focused, |d| d.shadow_lg())
            .when_some(hover_bg, |d, hb| d.hover(move |s| s.bg(hb)))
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
                                bp_trunc(rv.title, if is_danger { c.danger } else { c.foreground })
                                    .flex_none()
                                    .text_base()
                                    .font_bold(),
                            )
                            .when_some(fps_badge.flatten(), |h, (tag_label, is_live)| {
                                let accent = if is_live { c.green } else { c.primary };
                                h.child(
                                    bp_h_box(999.0, accent.opacity(0.16), accent.opacity(0.45))
                                        .w_auto()
                                        .flex_shrink_0()
                                        .gap_1()
                                        .px_2()
                                        .py_0p5()
                                        .text_xs()
                                        .font_bold()
                                        .text_color(if is_live {
                                            c.green
                                        } else {
                                            c.foreground.opacity(0.9)
                                        })
                                        .when(is_live, |p| p.child(bp_dot(0.375, c.green)))
                                        .child(tag_label),
                                )
                            }),
                    )
                    .when_some(rv.subtitle, |v, sub| {
                        v.child(bp_muted_xs(sub, c).line_clamp(2))
                    }),
            )
            .child(render_option_control(rv.control, focused, c))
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
        if banner_for_row.is_some() || section_el.is_some() || is_last {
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
        }
    }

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
        let rail_bg = page_rail_bg(c, 0.72, 0.90, cx);
        let row_bg = bp_modal_surface(c, 0.64, 0.88, cx);

        let (active_tab, focus) = (page.opt_tab, page.opt_focus);
        let active_overlay = self.overlay.is_some();
        let page_snap = self.tuning.as_ref().and_then(|t| t.page_perf_snapshot(cx));
        let fallback_snap;
        let snap = if let Some(s) = page_snap.as_ref() {
            &s.snap
        } else {
            fallback_snap = PerfSnapshot::read(
                &PerfScope::Game(game.id(), game.title.clone()),
                Some(&self.effective_game_settings(&game.id(), cx)),
                cx,
            );
            &fallback_snap
        };
        let ludusavi_missing = page.extras.ludusavi_installed == Some(false);
        let override_count = irori_ui::backend(cx)
            .settings
            .cached_overrides(&game.id())
            .map_or(0, |o| o.0.len());

        let left_rail = self.render_options_rail(
            OptionsRailArgs {
                game,
                c,
                active_tab,
                focus,
                active_overlay,
                page_snap: page_snap.as_ref(),
                snap,
                ludusavi_missing,
                override_count,
                rail_bg,
            },
            cx,
        );
        let items = self.options_items(game, state, active_tab, cx);
        let active_ix = page.opt_ix.min(items.len().saturating_sub(1));
        let content_focused = !active_overlay && focus == OptionsFocus::Content;

        // Keep 1 direct child per `OptionItem` so `page.opt_scroll.scroll_to_item(page.opt_ix)`
        // always maps 1:1 to every navigable row, even with section headings or banners above it.
        let mut pending_banner = options_pending_banner(active_tab, ludusavi_missing, c);
        let item_count = items.len();
        let list_children: Vec<AnyElement> = items
            .iter()
            .enumerate()
            .map(|(ix, item)| {
                let prev = ix.checked_sub(1).and_then(|p| items.get(p));
                let banner_for_row = (ix == 0).then(|| pending_banner.take()).flatten();
                self.render_option_row_item(
                    (ix, item, prev, item_count),
                    (game, state, active_tab, snap),
                    (content_focused && ix == active_ix, is_dark, c, row_bg),
                    banner_for_row,
                    cx,
                )
            })
            .collect();

        let kind = active_kind(cx);
        let banners = self.render_options_banners(
            game,
            state,
            active_tab,
            (page_snap.as_ref(), snap),
            (c, row_bg),
            cx,
        );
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
                bp_bordered_pill(
                    SharedString::from(active_tab.category_tag().to_uppercase()),
                    c.primary,
                    0.16,
                    0.40,
                )
                .rounded(rems(0.45)),
            )
            .when(active_tab.is_perf(), |d| {
                d.child(div().flex_1()).child(bp_header_pill_btn(
                    "bp-opt-reset-tab",
                    None,
                    Some(t("bigpicture.perf.reset")),
                    Some(glyph(GamepadInput::Alt, kind, c, cx)),
                    c,
                    Box::new(cx.listener(move |this, _, window, cx| {
                        this.with_bridge(Some(window), cx, |this, _, cx| {
                            if let Some(t) = this.tuning.as_ref() {
                                t.reset_options_perf_tab(active_tab, cx);
                            }
                        });
                        this.focus.focus(window, cx);
                    })),
                ))
            });

        let content_pane = v_flex()
            .flex_1()
            .min_w_0()
            .max_w(rems(72.0))
            .h_full()
            .min_h_0()
            .gap_2()
            .child(pane_header)
            .children(banners)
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
            )
            .into_any_element();

        let narrow_tabs = bp_h_box(0.85, rail_bg, c.foreground.opacity(0.10))
            .flex_shrink_0()
            .flex_wrap()
            .gap_1p5()
            .p_2()
            .children(
                self.visible_options_tabs(&game.id(), cx)
                    .into_iter()
                    .map(|tab| {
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
                    }),
            )
            .into_any_element();

        split_subview(m, OPTIONS_MAX_W, left_rail, Some(narrow_tabs), content_pane)
    }
}
