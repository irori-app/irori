//! Full-height left drawer with a compact tab rail and contextual controls.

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
use irori_ui::style::KeyboardFocusable as _;

use super::{QuickAccessDrawer, QuickRow, QuickTab};
use crate::gamepad::GamepadInput;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::glyphs::{active_kind, glyph};
use irori_ui_bigpicture::hooks::{BpHostAction, BpHostSnapshot};
use irori_ui_bigpicture::layout::Metrics;

use irori_ui_bigpicture::row_helpers::{
    BP_DRAWER_WIDTH, bp_chip, bp_dot, bp_h_box, bp_tint, bp_trunc, bp_v_box,
};
use irori_ui_bigpicture::tab_rail::{bp_modal_surface, bp_pill};
use irori_ui_bigpicture::types::{Overlay, clock_text, game_title_or_id};

const RADIUS: f32 = 1.375;

fn quick_drawer_sheen(c: Colors, cx: &gpui_kit::App) -> Option<gpui_kit::Div> {
    (!irori_ui::theme::reduce_transparency(cx)).then(|| {
        div()
            .absolute()
            .inset_0()
            .rounded(rems(RADIUS))
            .bg(linear_gradient(
                140.0,
                linear_color_stop(bp_tint(c.muted_foreground, c, 0.075, 0.10), 0.0),
                linear_color_stop(c.background.opacity(0.), 1.0),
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
        if matches!(self.host.current_overlay(cx), Some(Overlay::Menu { ix: cur }) if self.resolve_focus(cur,&self.rows_now(cx))!=Some(row_ix))
        {
            self.focus_anchor = None;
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
        bp_h_box(0.875, c.background, c.foreground.opacity(0.07))
            .id("bp-qa-tabs")
            .role(Role::TabList)
            .flex_shrink_0()
            .h(rems(3.5))
            .px_2()
            .gap_1()
            .child(div().mr_1().flex_shrink_0().child(prev_g))
            .children(visible_tabs.into_iter().map(|tab| {
                let active = self.tab == tab;
                let host = self.host.clone();
                let warn = tab == QuickTab::System && irori_ui::backend(cx).unreadable_logins();
                h_flex()
                    .id(SharedString::from(format!("bp-qa-tab-{tab:?}")))
                    .debug_selector(move || format!("bp-qa-tab-{tab:?}"))
                    .role(Role::Tab)
                    .aria_label(tab.label())
                    .aria_selected(active)
                    .keyboard_focusable(cx)
                    .relative()
                    .flex_1()
                    .w_0()
                    .h(rems(2.75))
                    .justify_center()
                    .items_center()
                    .rounded(rems(0.625))
                    .cursor_pointer()
                    .text_color(if active {
                        c.primary
                    } else {
                        c.muted_foreground
                    })
                    .when(active, |d| {
                        d.bg(c.primary.opacity(0.13)).child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left_2()
                                .right_2()
                                .h(rems(0.125))
                                .rounded_full()
                                .bg(c.primary),
                        )
                    })
                    .when(!active, |d| d.hover(|d| d.bg(c.foreground.opacity(0.08))))
                    .child(Icon::new(tab.icon()).size(rems(1.375)))
                    .when(warn, |d| {
                        d.child(
                            div()
                                .absolute()
                                .right_1()
                                .top_1()
                                .child(bp_dot(0.375, c.yellow)),
                        )
                    })
                    // The host synchronously reopens this same drawer via on_open.
                    // Do not hold a drawer entity lease across that call.
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        host.open_quick_access(tab, cx);
                        host.refocus(window, cx);
                    })
            }))
            .child(div().ml_1().flex_shrink_0().child(next_g))
            .into_any_element()
    }

    pub(crate) fn render_quick_access(
        &mut self,
        ix: usize,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = c.console_panel(cx);
        let snap = self.host.read_snapshot(cx);
        if self.tab == QuickTab::Audio {
            self.refresh_volume(&snap, cx);
        }
        let kind = active_kind(cx);
        let rows = self.quick_rows(&snap, cx);
        let raw = ix;
        let ix = self.resolve_focus(raw, &rows).unwrap_or(0);
        self.focus_anchor = rows.get(ix).cloned().map(|row| (self.tab, raw, row));
        let running = irori_ui::activity::visible(cx);
        let nested = self.customizing || self.pending_end.is_some();
        let footer = self.render_quick_footer(&snap, rows.get(ix), c, cx);

        let pinned_running =
            (self.pending_end.is_none() && self.tab != QuickTab::Menu && running.len() == 1)
                .then(|| running.first().filter(|e| e.controls()).cloned())
                .flatten()
                .map(|entry| {
                    let check = entry.clone();
                    let game_id = entry.game.clone();
                    let title = game_title_or_id(&game_id, cx);
                    let (resume_id, stop_id) = (game_id.clone(), game_id);
                    let resume_host = self.host.clone();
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
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if !irori_ui::activity::current(&entry, cx) {
                                    return;
                                }
                                this.activate_quick_row(
                                    super::QuickRow::StopGame(stop_id.clone()),
                                    window,
                                    cx,
                                );
                            })),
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

        let mut row_els = self.render_grouped_quick_rows(&snap, rows, ix, c, cx);
        // Auxiliary status should scroll with the first command, especially at
        // large interface scales. Keep one scroll child per focus target.
        let passive =
            !nested && self.tab == QuickTab::Menu && running.iter().any(|e| !e.controls());
        if (media_card.is_some()
            || controller_cards.is_some()
            || uinput_banner.is_some()
            || passive)
            && !row_els.is_empty()
        {
            let first = row_els.remove(0);
            row_els.insert(
                0,
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .gap_2()
                    .when(passive, |d| {
                        d.children(running.iter().filter(|e| !e.controls()).map(|e| {
                            let title = game_title_or_id(&e.game, cx);
                            bp_trunc(irori_ui::activity::title(e, &title), c.foreground)
                                .px_2()
                                .py_1()
                        }))
                    })
                    .when_some(media_card, |d, card| d.child(card))
                    .when_some(controller_cards, |d, cards| d.child(cards))
                    .when_some(uinput_banner, |d, banner| d.child(banner))
                    .child(first)
                    .into_any_element(),
            );
        }
        let inset = 1.;
        let width = BP_DRAWER_WIDTH.min(m.width - inset * 2.);
        let reduced = irori_ui::style::reduce_motion(cx);
        let glass_bg = bp_modal_surface(c, 0.985, 0.99, cx);

        bp_v_box(RADIUS, glass_bg, bp_tint(c.foreground, c, 0.16, 0.16))
            .id("bp-menu")
            .role(Role::Dialog)
            .aria_label(self.title())
            .absolute()
            .top(rems(inset))
            .h(rems(m.height - 2. * inset))
            .w(rems(width))
            .p(rems(1.0625))
            .gap(rems(if m.compact { 0.5 } else { 0.8125 }))
            .overflow_hidden()
            .shadow_2xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .when_some(quick_drawer_sheen(c, cx), |d, el| d.child(el))
            .child(self.render_quick_header(c, cx))
            .when(!nested, |d| {
                d.child(self.render_quick_tab_rail(&snap, kind, c, cx))
            })
            .when_some(pinned_running, |d, card| d.child(card))
            .when(self.pending_end.is_some(), |d| {
                d.child(
                    div()
                        .text_sm()
                        .text_color(c.danger)
                        .child(t("bigpicture.quick.unsaved")),
                )
            })
            .child(
                v_flex()
                    .id("bp-qa-rows")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.qa_scroll)
                    .gap_1p5()
                    .children(row_els),
            )
            .child(footer)
            .with_animation(
                "bp-menu-in",
                Animation::new(STANDARD).with_easing(gpui_kit::ease_out_quint()),
                move |el, t| {
                    el.left(rems(if reduced {
                        inset
                    } else {
                        inset - (width + inset) * (1.0 - t)
                    }))
                },
            )
            .into_any_element()
    }

    fn render_quick_uinput_banner(
        &self,
        snap: &BpHostSnapshot,
        c: Colors,
        _cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if !cfg!(target_os = "linux") {
            return None;
        }
        let status = snap.system_hub.uinput_status.as_ref()?;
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

    fn title(&self) -> SharedString {
        if self.customizing {
            t("bigpicture.quick.customize")
        } else {
            self.tab.label()
        }
    }

    fn render_quick_header(&self, c: Colors, cx: &Context<Self>) -> AnyElement {
        let b = irori_ui::backend(cx);
        let offline = !b.is_online() || b.working_offline();
        h_flex()
            .w_full()
            .h(rems(2.3125))
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .when(!self.customizing, |d| d.child(BrandMark::new(rems(2.))))
            .when(self.customizing, |d| {
                d.child(
                    h_flex()
                        .id("bp-customize-back")
                        .size(rems(2.))
                        .role(Role::Button)
                        .aria_label(t("bigpicture.hint.back"))
                        .keyboard_focusable(cx)
                        .justify_center()
                        .items_center()
                        .cursor_pointer()
                        .text_color(c.foreground)
                        .child(Icon::new(IconName::ArrowLeft).size(rems(1.375)))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.set_customizing(false, cx);
                            this.host.refocus(window, cx);
                        })),
                )
            })
            .child(
                bp_trunc(self.title(), c.foreground)
                    .text_size(rems(1.625))
                    .font_extrabold(),
            )
            .when(offline, |d| {
                d.child(bp_pill(t("bigpicture.status.offline"), c.danger))
            })
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(c.muted_foreground)
                    .text_base()
                    .font_bold()
                    .child(clock_text()),
            )
            .into_any_element()
    }

    fn render_quick_footer(
        &self,
        snap: &BpHostSnapshot,
        row: Option<&QuickRow>,
        c: Colors,
        cx: &Context<Self>,
    ) -> AnyElement {
        let kind = active_kind(cx);
        h_flex()
            .w_full()
            .flex_shrink_0()
            .h(rems(2.75))
            .pt_2p5()
            .gap_4()
            .border_t_1()
            .border_color(c.foreground.opacity(0.14))
            .text_sm()
            .font_bold()
            .text_color(c.foreground.opacity(0.89))
            .children(self.row_hints(snap, row).into_iter().map(|(keys, label)| {
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .min_w_0()
                    .children(keys.into_iter().map(|key| glyph(key, kind, c, cx)))
                    .child(div().min_w_0().truncate().child(label))
            }))
            .into_any_element()
    }
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;
    use gpui_kit::{AppContext as _, Entity, Render, VisualTestContext, Window};
    use irori_ui_bigpicture::hooks::BpHost;
    use std::{cell::RefCell, rc::Rc};

    struct PointerFixture(Entity<QuickAccessDrawer>);

    impl Render for PointerFixture {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.0.update(cx, |d, cx| {
                let mut snap = BpHostSnapshot::default();
                snap.system_hub.brightness_pct = Some(50);
                let c = Colors::base(cx);
                v_flex()
                    .w(rems(26.))
                    .child(d.render_quick_tab_rail(&snap, None, c, cx))
                    .child(d.render_quick_row(&snap, 2, QuickRow::Brightness, false, c, cx))
            })
        }
    }

    #[gpui_kit::test]
    fn arrow_clicks_step_once_and_tab_clicks_can_reopen_the_drawer(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let backend = crate::test_support::start_backend();
        let steps = Rc::new(RefCell::new(Vec::new()));
        let targets = steps.clone();
        let drawer = cx.new(|cx| {
            let weak = cx.weak_entity();
            let mut host = BpHost::noop();
            host.run_action = Rc::new(move |action, _, _| {
                if let BpHostAction::StepBrightness(delta) = action {
                    targets.borrow_mut().push(delta);
                }
            });
            host.open_quick_access = Rc::new(move |tab, cx| {
                weak.update(cx, |d: &mut QuickAccessDrawer, cx| {
                    d.open_quick_access(tab, cx)
                })
                .unwrap();
            });
            QuickAccessDrawer::new(host)
        });
        let (handle, _) = cx.update(|cx| {
            gpui_kit::init(cx);
            irori_ui::init(backend, cx);
            gpui_kit::open_window(Default::default(), cx, |_, cx| {
                cx.new(|_| PointerFixture(drawer.clone()))
            })
            .unwrap()
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        let mut click = |id| {
            vcx.update(|window, cx| window.draw(cx).clear(cx));
            let bounds = vcx
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("missing {id}"));
            vcx.simulate_click(bounds.center(), Default::default());
            vcx.run_until_parked();
        };
        click("bp-qa-decrease-2");
        click("bp-qa-increase-2");
        assert_eq!(*steps.borrow(), [-1, 1]);
        click("bp-qa-tab-Audio");
        vcx.update(|_, cx| assert_eq!(drawer.read(cx).tab, QuickTab::Audio));
    }
}
