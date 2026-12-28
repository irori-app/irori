//! Rendering for the unified 5-tab Right Quick Access sidebar (`Menu`,
//! `Performance`, `Audio`, `Controllers`, `System`) with frosted glass surface,
//! two-column console rows, inline Open Window close confirmation, integrated
//! media transport + volume bar, and a pinned Power footer on Menu.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, div,
    linear_color_stop, linear_gradient, rems,
};
use irori_ui::components::BrandMark;
use irori_ui::i18n::t;
use irori_ui::motion::STANDARD;

use super::{QuickAccessDrawer, QuickTab};
use crate::gamepad::GamepadInput;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::glyphs::{active_kind, glyph};
use irori_ui_bigpicture::hooks::{BpHostAction, BpHostSnapshot};
use irori_ui_bigpicture::layout::Metrics;
use irori_ui_bigpicture::overlay_state::downloads_summary;
use irori_ui_bigpicture::row_helpers::{
    bp_chip, bp_divider, bp_dot, bp_h_box, bp_muted_xs, bp_tint, bp_title, bp_trunc, bp_v_box,
};
use irori_ui_bigpicture::tab_rail::{bp_modal_surface, bp_pill};
use irori_ui_bigpicture::types::{Overlay, clock_text, game_title_or_id};

/// Width of the Quick Access drawer, in rem.
const SHEET_W: f32 = 28.5;

fn quick_drawer_sheen(c: Colors, cx: &gpui_kit::App) -> Option<gpui_kit::Div> {
    (!irori_ui::theme::reduce_transparency(cx)).then(|| {
        div()
            .absolute()
            .inset_0()
            .rounded(rems(1.25))
            .bg(linear_gradient(
                180.0,
                linear_color_stop(bp_tint(c.foreground, c, 0.04, 0.10), 0.0),
                linear_color_stop(c.background.opacity(0.06), 1.0),
            ))
    })
}

impl QuickAccessDrawer {
    pub(super) fn hover_quick_row(
        &mut self,
        row_ix: usize,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.host.current_overlay(cx), Some(Overlay::Menu { ix: cur }) if cur != row_ix)
        {
            self.host
                .run_action(BpHostAction::SetConfirmCloseWindow(None), window, cx);
            self.host
                .set_overlay(Some(Overlay::Menu { ix: row_ix }), cx);
            cx.notify();
        }
    }
    fn render_quick_tab_rail(
        &self,
        snap: &BpHostSnapshot,
        kind: Option<irori_ui::gamepad::ControllerKind>,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (prev_g, next_g) = (
            glyph(GamepadInput::PrevPage, kind, c, cx),
            glyph(GamepadInput::NextPage, kind, c, cx),
        );
        let visible_tabs = QuickTab::visible_tabs(snap.has_bp_tuning, snap.enhancer_restart_needed);
        bp_h_box(
            0.8,
            bp_tint(c.background, c, 0.44, 0.30),
            c.foreground.opacity(0.08),
        )
        .id("bp-qa-tabs")
        .role(Role::TabList)
        .p_1()
        .gap_1()
        .child(div().px_1().flex_shrink_0().child(prev_g))
        .children(visible_tabs.into_iter().map(|tab| {
            let active = self.tab == tab;
            let has_warn = tab == QuickTab::System && irori_ui::backend(cx).unreadable_logins();
            let tab_id = SharedString::from(format!("bp-qa-tab-{tab:?}"));
            let selector = tab_id.clone();
            let host = self.host.clone();
            h_flex()
                .id(tab_id)
                .debug_selector(move || selector.to_string())
                .role(Role::Tab)
                .aria_selected(active)
                .h(rems(2.15))
                .gap_1()
                .justify_center()
                .items_center()
                .rounded(rems(0.55))
                .cursor_pointer()
                .map(|d| {
                    if active {
                        d.flex_shrink_0()
                            .px_2p5()
                            .bg(c.primary)
                            .text_color(c.primary_foreground)
                            .shadow_sm()
                    } else {
                        d.flex_1()
                            .w_0()
                            .text_color(c.muted_foreground)
                            .hover(|s| s.bg(c.foreground.opacity(0.08)).text_color(c.foreground))
                    }
                })
                .child(Icon::new(tab.icon()).small())
                .when(active, |d| {
                    d.child(
                        div()
                            .text_xs()
                            .font_bold()
                            .whitespace_nowrap()
                            .child(tab.label()),
                    )
                })
                .when(has_warn, |d| {
                    d.child(bp_dot(
                        0.375,
                        if active {
                            c.primary_foreground
                        } else {
                            c.yellow
                        },
                    ))
                })
                .on_click(move |_, window, cx| {
                    host.run_action(BpHostAction::SetConfirmCloseWindow(None), window, cx);
                    host.open_quick_access(tab, cx);
                    host.refocus(window, cx);
                })
        }))
        .child(div().px_1().flex_shrink_0().child(next_g))
        .into_any_element()
    }

    pub(crate) fn render_quick_access(
        &self,
        ix: usize,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let snap = self.host.read_snapshot(cx);
        let kind = active_kind(cx);
        let rows = self.quick_rows(&snap, cx);
        let ix = ix.min(rows.len().saturating_sub(1));
        let running = irori_ui::activity::visible(cx);
        let tab_rail = self.render_quick_tab_rail(&snap, kind, c, cx);

        let pinned_running = (self.tab != QuickTab::Menu)
            .then(|| {
                running
                    .first()
                    .filter(|e| e.controls() && running.len() == 1)
                    .cloned()
            })
            .flatten()
            .map(|entry| {
                let check = entry.clone();
                let game_id = entry.game.clone();
                let title = game_title_or_id(&game_id, cx);
                let (resume_id, stop_id) = (game_id.clone(), game_id);
                let (resume_host, stop_host) = (self.host.clone(), self.host.clone());
                bp_h_box(
                    0.8,
                    bp_tint(c.primary, c, 0.16, 0.10),
                    c.primary.opacity(0.45),
                )
                .id("bp-qa-running")
                .px_3()
                .py_2()
                .gap_2()
                .child(bp_dot(0.5, c.primary))
                .child(bp_trunc(title.into(), c.foreground).font_semibold())
                .child(
                    bp_chip(
                        t("bigpicture.action.resume"),
                        c.primary,
                        c.primary_foreground,
                    )
                    .id("bp-qa-running-resume")
                    .flex()
                    .items_center()
                    .px_2p5()
                    .h(rems(1.85))
                    .cursor_pointer()
                    .font_bold()
                    .on_click(move |_, window, cx| {
                        if !irori_ui::activity::current(&check, cx) {
                            return;
                        }
                        resume_host.set_overlay(None, cx);
                        resume_host.run_action(
                            BpHostAction::ResumeRunningGame(resume_id.clone()),
                            window,
                            cx,
                        );
                    }),
                )
                .child(
                    bp_h_box(999.0, c.danger.opacity(0.18), c.danger.opacity(0.5))
                        .id("bp-qa-running-stop")
                        .w_auto()
                        .flex_shrink_0()
                        .px_2()
                        .h(rems(1.85))
                        .text_color(c.danger)
                        .cursor_pointer()
                        .child(Icon::new(IconName::Square).xsmall())
                        .on_click(move |_, window, cx| {
                            if !irori_ui::activity::current(&entry, cx) {
                                return;
                            }
                            stop_host.set_overlay(None, cx);
                            stop_host.run_action(
                                BpHostAction::StopRunningGame(stop_id.clone()),
                                window,
                                cx,
                            );
                        }),
                )
            });

        let media_card = (self.tab == QuickTab::Audio)
            .then(|| self.render_quick_media_card(c, cx))
            .flatten();
        let controller_cards =
            (self.tab == QuickTab::Controllers).then(|| self.render_quick_controller_cards(c, cx));
        let uinput_banner = (self.tab == QuickTab::Controllers)
            .then(|| self.render_quick_uinput_banner(&snap, c, cx))
            .flatten();

        let (row_els, pinned_footer) = self.render_grouped_quick_rows(&snap, rows, ix, c, cx);

        let width = SHEET_W.min(m.width * 0.9);
        let inset = 0.9_f32;
        let header = self.render_quick_header(c, cx);
        let glass_bg = bp_modal_surface(c, 0.92, 0.97, cx);
        let sheen = quick_drawer_sheen(c, cx);
        let top_offset = m.top_bar + 0.35;
        let max_height = (m.height - top_offset - 3.6).max(18.0);

        bp_v_box(1.25, glass_bg, bp_tint(c.foreground, c, 0.14, 0.16))
            .id("bp-menu")
            .role(Role::Dialog)
            .aria_label(self.tab.label())
            .absolute()
            .top(rems(top_offset))
            .max_h(rems(max_height))
            .w(rems(width))
            .p_5()
            .gap_3()
            .overflow_hidden()
            .shadow_2xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .when_some(sheen, |d, el| d.child(el))
            .child(header)
            .when_some(pinned_running, |d, card| d.child(card))
            .child(tab_rail)
            .when(self.tab == QuickTab::Performance, |d| {
                d.child(bp_muted_xs(t("bigpicture.quick.perf_hint"), c).px_1())
            })
            .when_some(media_card, |d, card| d.child(card))
            .when_some(controller_cards, |d, cards| d.child(cards))
            .when_some(uinput_banner, |d, banner| d.child(banner))
            .child(
                v_flex()
                    .id("bp-qa-rows")
                    .flex_shrink_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.qa_scroll)
                    .children(running.iter().filter(|e| !e.controls()).map(|e| {
                        let title = game_title_or_id(&e.game, cx);
                        bp_trunc(irori_ui::activity::title(e, &title), c.foreground)
                            .px_2()
                            .py_1()
                    }))
                    .gap_1()
                    .children(row_els),
            )
            .when_some(pinned_footer, |d, footer| {
                d.child(
                    v_flex()
                        .w_full()
                        .gap_1p5()
                        .child(bp_divider(c))
                        .child(footer),
                )
            })
            .with_animation(
                "bp-menu-in",
                Animation::new(STANDARD).with_easing(gpui_kit::ease_out_quint()),
                move |el, t| el.right(rems(inset - (width + inset) * (1.0 - t))),
            )
            .into_any_element()
    }

    fn render_quick_uinput_banner(
        &self,
        snap: &BpHostSnapshot,
        c: Colors,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if !cfg!(target_os = "linux") {
            return None;
        }
        let status = snap
            .system_hub
            .uinput_status
            .clone()
            .unwrap_or_else(|| irori_ui::backend(cx).uinput_status());
        let key = match status {
            irori_ui::gamepad::UinputStatus::MissingDevice => {
                "bigpicture.quick.virtual_xbox_pad_missing"
            }
            irori_ui::gamepad::UinputStatus::PermissionDenied { .. } => {
                "bigpicture.quick.virtual_xbox_pad_denied"
            }
            _ => return None,
        };
        Some(
            bp_h_box(0.65, c.yellow.opacity(0.14), c.yellow.opacity(0.45))
                .id("bp-qa-uinput-diag")
                .px_2p5()
                .py_2()
                .gap_2()
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .xsmall()
                        .text_color(c.yellow),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(c.foreground)
                        .child(t(key)),
                )
                .into_any_element(),
        )
    }

    fn render_quick_header(&self, c: Colors, cx: &Context<Self>) -> AnyElement {
        let b = irori_ui::backend(cx);
        let offline = !b.is_online() || b.working_offline();
        let header_right = downloads_summary(cx).map_or_else(
            || {
                bp_muted_xs(clock_text(), c)
                    .text_sm()
                    .font_semibold()
                    .into_any_element()
            },
            |dl| {
                bp_chip(dl, c.primary.opacity(0.18), c.foreground)
                    .px_2p5()
                    .max_w(rems(9.5))
                    .min_w_0()
                    .truncate()
                    .into_any_element()
            },
        );
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(BrandMark::new(rems(1.35)))
                    .child(bp_title(self.tab.label(), c).font_bold()),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .when(offline, |d| {
                        d.child(bp_pill(t("bigpicture.status.offline"), c.danger))
                    })
                    .child(header_right),
            )
            .into_any_element()
    }
}
