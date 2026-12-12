//! Rendering for the large 10-foot Performance Studio modal (`Overlay::PerfStudio`).

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rems,
};
use irori_ui::components::StoreLogo;
use irori_ui::i18n::t;
use irori_ui::motion::rise_in;

use super::actions::PerfSnapshot;
use super::preview::render_perf_preview;
use super::rows::{RowControl, section_heading_before};
use super::{PerfRow, PerfScope, PerfTab};
use crate::gamepad::GamepadInput;
use crate::layout::Metrics;
use crate::view::glyphs::{active_kind, glyph};
use crate::view::{BigPictureView, Colors};

impl BigPictureView {
    pub(crate) fn render_perf_studio(
        &self,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(st) = self.perf_studio.as_ref() else {
            return div().into_any_element();
        };
        let is_dark = c.background.l < 0.5;
        let kind = active_kind(cx);
        let snap = self.perf_snapshot(cx);
        let rows = self.perf_studio_rows(cx);
        let active_ix = st.ix.min(rows.len().saturating_sub(1));
        let has_running = !irori_ui::backend(cx).running_games().is_empty();

        let scope_label: SharedString = match &st.scope {
            PerfScope::Global => t("bigpicture.perf.scope_global"),
            PerfScope::Game(_, title) => SharedString::from(title.clone()),
        };
        let scope_store_icon = match &st.scope {
            PerfScope::Game(id, _) => StoreLogo::of_runner(id.runner),
            PerfScope::Global => None,
        };
        let can_switch_scope = st.candidate_game.is_some()
            || irori_ui::models(cx)
                .library
                .read(cx)
                .snapshot
                .games
                .iter()
                .any(|g| g.is_installed && !g.runner().is_read_only());

        let header = h_flex()
            .w_full()
            .justify_between()
            .items_center()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .min_w_0()
                    .child(Icon::new(IconName::Gauge).text_color(c.primary))
                    .child(
                        div()
                            .text_2xl()
                            .font_bold()
                            .child(t("bigpicture.perf.title")),
                    )
                    .child(
                        h_flex()
                            .id("bp-perf-scope")
                            .px_3()
                            .h(rems(2.15))
                            .gap_2()
                            .items_center()
                            .rounded_full()
                            .bg(c.primary.opacity(if is_dark { 0.2 } else { 0.14 }))
                            .border_1()
                            .border_color(c.primary.opacity(0.55))
                            .when(can_switch_scope, |d| {
                                d.cursor_pointer().hover(|s| s.bg(c.primary.opacity(0.28)))
                            })
                            .when(can_switch_scope, |d| {
                                d.child(glyph(GamepadInput::Search, kind, c, cx))
                            })
                            .map(|d| match scope_store_icon {
                                Some(logo) => d.child(logo.icon().small().text_color(c.primary)),
                                None => d.child(
                                    Icon::new(match st.scope {
                                        PerfScope::Global => IconName::Globe,
                                        PerfScope::Game(_, _) => IconName::Gamepad2,
                                    })
                                    .small()
                                    .text_color(c.primary),
                                ),
                            })
                            .child(
                                div()
                                    .max_w(rems(18.0))
                                    .truncate()
                                    .text_sm()
                                    .font_semibold()
                                    .child(scope_label),
                            )
                            .when(can_switch_scope, |d| {
                                d.child(
                                    Icon::new(IconName::ChevronDown)
                                        .xsmall()
                                        .text_color(c.primary),
                                )
                            })
                            .when(can_switch_scope, |d| {
                                d.on_click(cx.listener(|this, _, window, cx| {
                                    this.perf_studio_toggle_scope(cx);
                                    this.focus.focus(window, cx);
                                }))
                            }),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        h_flex()
                            .id("bp-perf-reset")
                            .px_3()
                            .h(rems(2.15))
                            .gap_1p5()
                            .items_center()
                            .rounded_full()
                            .bg(c.foreground.opacity(if is_dark { 0.08 } else { 0.06 }))
                            .border_1()
                            .border_color(c.foreground.opacity(0.10))
                            .cursor_pointer()
                            .hover(|s| s.bg(c.foreground.opacity(0.14)))
                            .text_sm()
                            .child(glyph(GamepadInput::Alt, kind, c, cx))
                            .child(Icon::new(IconName::RotateCcw).xsmall())
                            .child(t("bigpicture.perf.reset"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.perf_studio_reset_tab(cx);
                                this.focus.focus(window, cx);
                            })),
                    )
                    .child(
                        h_flex()
                            .id("bp-perf-close")
                            .w(rems(2.15))
                            .h(rems(2.15))
                            .justify_center()
                            .items_center()
                            .rounded_full()
                            .bg(c.foreground.opacity(if is_dark { 0.08 } else { 0.06 }))
                            .border_1()
                            .border_color(c.foreground.opacity(0.10))
                            .cursor_pointer()
                            .hover(|s| s.bg(c.foreground.opacity(0.14)))
                            .child(Icon::new(IconName::X).small())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_perf_studio(cx);
                                this.focus.focus(window, cx);
                            })),
                    ),
            );

        let tab_rail = h_flex()
            .id("bp-perf-tabs")
            .role(Role::TabList)
            .w_full()
            .p_1()
            .gap_1()
            .items_center()
            .rounded(rems(0.85))
            .bg(c.background.opacity(if is_dark { 0.55 } else { 0.65 }))
            .border_1()
            .border_color(c.foreground.opacity(0.09))
            .child(
                div()
                    .px_1p5()
                    .flex_shrink_0()
                    .child(glyph(GamepadInput::PrevPage, kind, c, cx)),
            )
            .children(PerfTab::visible(has_running).iter().copied().map(|tab| {
                let active = st.tab == tab;
                h_flex()
                    .id(SharedString::from(format!("bp-perf-tab-{tab:?}")))
                    .role(Role::Tab)
                    .aria_selected(active)
                    .flex_1()
                    .h(rems(2.35))
                    .px_3()
                    .gap_2()
                    .justify_center()
                    .items_center()
                    .rounded(rems(0.65))
                    .border_1()
                    .cursor_pointer()
                    .text_sm()
                    .map(|d| {
                        if active {
                            d.bg(c.primary.opacity(if is_dark { 0.22 } else { 0.16 }))
                                .border_color(c.primary.opacity(0.72))
                                .font_bold()
                                .text_color(c.foreground)
                        } else {
                            d.border_color(gpui_kit::transparent_black())
                                .font_semibold()
                                .text_color(c.muted_foreground)
                                .hover(|s| {
                                    s.bg(c.foreground.opacity(0.08)).text_color(c.foreground)
                                })
                        }
                    })
                    .child(Icon::new(tab.icon()).xsmall().text_color(if active {
                        c.primary
                    } else {
                        c.muted_foreground
                    }))
                    .child(div().truncate().child(tab.label()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(st) = this.perf_studio.as_mut() {
                            st.tab = tab;
                            st.ix = 0;
                            st.scroll.scroll_to_item(0);
                            st.status_msg = None;
                        }
                        this.focus.focus(window, cx);
                        cx.notify();
                    }))
            }))
            .child(div().px_1p5().flex_shrink_0().child(glyph(
                GamepadInput::NextPage,
                kind,
                c,
                cx,
            )));

        // Keep one direct child per `PerfRow` so `st.scroll.scroll_to_item(st.ix)`
        // maps 1:1 to every navigable row even when section headings appear above it.
        let mut list_items: Vec<AnyElement> = Vec::with_capacity(rows.len().max(1));
        if rows.is_empty() {
            list_items.push(
                div()
                    .p_6()
                    .text_base()
                    .text_color(c.muted_foreground)
                    .child(t("bigpicture.perf.linux_only"))
                    .into_any_element(),
            );
        } else {
            for (i, row) in rows.iter().enumerate() {
                let heading =
                    section_heading_before(st.tab, &st.scope, row, rows.get(i.wrapping_sub(1)));
                let row_el = self.render_perf_row(
                    i,
                    row,
                    i == active_ix && st.steam_confirm.is_none(),
                    &snap,
                    c,
                    is_dark,
                    cx,
                );
                let item = match heading {
                    Some(title) => v_flex()
                        .w_full()
                        .gap_1p5()
                        .child(
                            div().pt_2p5().px_3().child(
                                div()
                                    .pt_1p5()
                                    .border_t_1()
                                    .border_color(c.foreground.opacity(0.08))
                                    .text_xs()
                                    .font_bold()
                                    .text_color(c.muted_foreground)
                                    .child(SharedString::from(title.to_uppercase())),
                            ),
                        )
                        .child(row_el)
                        .into_any_element(),
                    None => row_el,
                };
                list_items.push(item);
            }
        }

        let left_col = v_flex()
            .id("bp-perf-controls")
            .track_scroll(&st.scroll)
            .flex_1()
            .min_w_0()
            .h_full()
            .gap_1p5()
            .pr_2()
            .overflow_y_scroll()
            .children(list_items);

        let right_col = div()
            .w(rems(22.5))
            .max_w(rems((m.width * 0.35).max(16.0)))
            .flex_shrink_0()
            .h_full()
            .child(render_perf_preview(st, &snap, c));

        let show_restart = has_running && self.enhancer_restart_needed;
        let has_footer = st.steam_confirm.is_some()
            || st.busy_label.is_some()
            || st.status_msg.is_some()
            || show_restart;
        let footer = has_footer.then(|| {
            if let Some(choice) = st.steam_confirm {
                h_flex()
                    .w_full()
                    .p_3()
                    .rounded(rems(0.8))
                    .bg(c.primary.opacity(if is_dark { 0.14 } else { 0.10 }))
                    .border_1()
                    .border_color(c.primary.opacity(0.55))
                    .justify_between()
                    .items_center()
                    .gap_3()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .items_center()
                            .child(
                                Icon::new(IconName::TriangleAlert)
                                    .small()
                                    .text_color(c.primary),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_sm()
                                    .font_medium()
                                    .text_color(c.foreground)
                                    .child(t("bigpicture.perf.steam_confirm_close")),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .gap_2()
                            .child(
                                h_flex()
                                    .id("bp-perf-steam-confirm-yes")
                                    .px_3p5()
                                    .h(rems(2.2))
                                    .items_center()
                                    .rounded_full()
                                    .border_1()
                                    .cursor_pointer()
                                    .text_sm()
                                    .font_bold()
                                    .map(|d| {
                                        if choice == 0 {
                                            d.bg(c.primary)
                                                .border_color(c.primary)
                                                .text_color(c.primary_foreground)
                                        } else {
                                            d.bg(c.foreground.opacity(0.08))
                                                .border_color(c.border)
                                                .text_color(c.foreground)
                                        }
                                    })
                                    .child(t("bigpicture.perf.steam_confirm_btn"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.trigger_perf_steam_apply(true, cx);
                                        this.focus.focus(window, cx);
                                    })),
                            )
                            .child(
                                h_flex()
                                    .id("bp-perf-steam-confirm-no")
                                    .px_3p5()
                                    .h(rems(2.2))
                                    .items_center()
                                    .rounded_full()
                                    .border_1()
                                    .cursor_pointer()
                                    .text_sm()
                                    .font_semibold()
                                    .map(|d| {
                                        if choice == 1 {
                                            d.bg(c.primary.opacity(0.24))
                                                .border_color(c.primary.opacity(0.85))
                                                .text_color(c.foreground)
                                        } else {
                                            d.bg(c.foreground.opacity(0.08))
                                                .border_color(c.border)
                                                .text_color(c.muted_foreground)
                                        }
                                    })
                                    .child(t("bigpicture.hint.cancel"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if let Some(st) = this.perf_studio.as_mut() {
                                            st.steam_confirm = None;
                                        }
                                        this.focus.focus(window, cx);
                                        cx.notify();
                                    })),
                            ),
                    )
                    .into_any_element()
            } else {
                h_flex()
                    .w_full()
                    .pt_2p5()
                    .border_t_1()
                    .border_color(c.foreground.opacity(0.09))
                    .justify_between()
                    .items_center()
                    .gap_3()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .min_w_0()
                            .flex_1()
                            .when_some(st.busy_label.clone(), |d, label| {
                                d.child(Spinner::new())
                                    .child(div().text_sm().truncate().child(label))
                            })
                            .when(st.busy_label.is_none(), |d| {
                                d.when_some(st.status_msg.clone(), |d, (msg, is_err)| {
                                    d.child(
                                        div()
                                            .text_sm()
                                            .truncate()
                                            .text_color(if is_err { c.danger } else { c.primary })
                                            .child(msg),
                                    )
                                })
                            }),
                    )
                    .when(show_restart, |d| {
                        d.child(
                            h_flex()
                                .id("bp-perf-restart")
                                .px_4()
                                .h(rems(2.3))
                                .gap_2()
                                .items_center()
                                .rounded_full()
                                .bg(c.primary)
                                .text_color(c.primary_foreground)
                                .font_semibold()
                                .text_sm()
                                .cursor_pointer()
                                .hover(|s| s.opacity(0.9))
                                .child(Icon::new(IconName::RotateCw).small())
                                .child(t("bigpicture.quick.save_and_restart"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.perf_studio_restart_game(cx);
                                    this.focus.focus(window, cx);
                                })),
                        )
                    })
                    .into_any_element()
            }
        });

        let modal_w = (m.width * 0.86).clamp(48.0, 78.0).min(m.width - 2.0);
        let modal_h = (m.height * 0.84).clamp(26.0, 45.0).min(m.height - 4.0);
        let modal_bg = if irori_ui::theme::reduce_transparency(cx) {
            c.popover
        } else {
            c.popover.opacity(if is_dark { 0.90 } else { 0.96 })
        };

        let modal = v_flex()
            .id("bp-perf-studio")
            .role(Role::Dialog)
            .aria_label(t("bigpicture.perf.title"))
            .relative()
            .w(rems(modal_w))
            .h(rems(modal_h))
            .p_6()
            .gap_4()
            .rounded(rems(1.1))
            .bg(modal_bg)
            .border_1()
            .border_color(c.foreground.opacity(0.12))
            .shadow_2xl()
            .child(header)
            .child(tab_rail)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .gap_4()
                    .child(left_col)
                    .child(right_col),
            )
            .children(footer)
            .when_some(
                self.render_perf_scope_picker(c, is_dark, cx),
                |d, picker| d.child(picker),
            );

        let modal_el = if irori_ui::style::reduce_motion(cx) {
            modal.into_any_element()
        } else {
            rise_in("bp-perf-studio-in", modal, 14.0)
        };

        div()
            .absolute()
            .inset_0()
            .pb(rems(2.4))
            .flex()
            .items_center()
            .justify_center()
            .child(modal_el)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_perf_row(
        &self,
        ix: usize,
        row: &PerfRow,
        focused: bool,
        snap: &PerfSnapshot,
        c: Colors,
        is_dark: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (label, control) = self.perf_row_meta(row, snap);
        let is_steam_apply = matches!(row, PerfRow::SteamApply);
        let disabled_reason: Option<SharedString> = match &control {
            RowControl::DisabledToggle { reason, .. } => Some(reason.clone()),
            _ => None,
        };
        let row_click = row.clone();
        let row_dec = row.clone();
        let row_inc = row.clone();

        let control_el: AnyElement = match control {
            RowControl::Toggle(on) | RowControl::DisabledToggle { on, .. } => h_flex()
                .px_3()
                .h(rems(1.75))
                .items_center()
                .rounded_full()
                .text_xs()
                .font_bold()
                .map(|d| {
                    if on {
                        d.bg(c.primary)
                            .text_color(c.primary_foreground)
                            .child(t("bigpicture.toggle.on"))
                    } else {
                        d.bg(c.foreground.opacity(if is_dark { 0.11 } else { 0.08 }))
                            .text_color(c.muted_foreground)
                            .child(t("bigpicture.toggle.off"))
                    }
                })
                .into_any_element(),
            RowControl::Stepper { label: val, fill } => h_flex()
                .gap_2()
                .items_center()
                .when_some(fill, |d, pct| {
                    let frac = pct.clamp(0.0, 1.0);
                    d.child(
                        div()
                            .w(rems(4.5))
                            .h(px(6.0))
                            .rounded_full()
                            .bg(c.foreground.opacity(if is_dark { 0.14 } else { 0.12 }))
                            .child(
                                div()
                                    .w(rems(4.5 * frac))
                                    .h_full()
                                    .rounded_full()
                                    .bg(c.primary),
                            ),
                    )
                })
                .child(
                    h_flex()
                        .id(SharedString::from(format!("bp-perf-dec-{ix}")))
                        .w(rems(1.65))
                        .h(rems(1.65))
                        .justify_center()
                        .items_center()
                        .rounded_full()
                        .bg(c.foreground.opacity(if is_dark { 0.1 } else { 0.08 }))
                        .hover(|s| s.bg(c.foreground.opacity(0.18)))
                        .cursor_pointer()
                        .child(Icon::new(IconName::ChevronLeft).xsmall())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            if let Some(st) = this.perf_studio.as_mut() {
                                st.ix = ix;
                            }
                            this.perf_studio_apply_row(row_dec.clone(), -1, cx);
                            this.focus.focus(window, cx);
                        })),
                )
                .child(
                    div()
                        .min_w(rems(7.2))
                        .text_center()
                        .text_sm()
                        .font_semibold()
                        .text_color(c.foreground)
                        .child(val),
                )
                .child(
                    h_flex()
                        .id(SharedString::from(format!("bp-perf-inc-{ix}")))
                        .w(rems(1.65))
                        .h(rems(1.65))
                        .justify_center()
                        .items_center()
                        .rounded_full()
                        .bg(c.foreground.opacity(if is_dark { 0.1 } else { 0.08 }))
                        .hover(|s| s.bg(c.foreground.opacity(0.18)))
                        .cursor_pointer()
                        .child(Icon::new(IconName::ChevronRight).xsmall())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            if let Some(st) = this.perf_studio.as_mut() {
                                st.ix = ix;
                            }
                            this.perf_studio_apply_row(row_inc.clone(), 1, cx);
                            this.focus.focus(window, cx);
                        })),
                )
                .into_any_element(),
            RowControl::Action {
                label: badge,
                installed,
            } => h_flex()
                .px_3()
                .h(rems(1.85))
                .gap_1p5()
                .items_center()
                .rounded_full()
                .text_xs()
                .font_bold()
                .map(|d| {
                    if installed {
                        d.bg(c.primary.opacity(0.18))
                            .text_color(c.primary)
                            .child(Icon::new(IconName::Check).xsmall())
                    } else {
                        d.bg(c.primary).text_color(c.primary_foreground).child(
                            Icon::new(if is_steam_apply {
                                IconName::RefreshCw
                            } else {
                                IconName::Download
                            })
                            .xsmall(),
                        )
                    }
                })
                .child(badge)
                .into_any_element(),
        };

        let is_disabled = disabled_reason.is_some();
        let label_el: AnyElement = match disabled_reason {
            Some(reason) => v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(div().truncate().text_base().child(label.clone()))
                .child(
                    div()
                        .truncate()
                        .text_xs()
                        .font_normal()
                        .text_color(c.muted_foreground)
                        .child(reason),
                )
                .into_any_element(),
            None => div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_base()
                .child(label.clone())
                .into_any_element(),
        };

        h_flex()
            .id(SharedString::from(format!("bp-perf-row-{ix}")))
            .role(Role::MenuItem)
            .aria_label(label)
            .aria_selected(focused)
            .when(focused, |d| d.aria_active_descendant())
            .w_full()
            .min_h(rems(if is_disabled { 3.3 } else { 2.8 }))
            .px_4()
            .py_1p5()
            .gap_3()
            .justify_between()
            .items_center()
            .rounded(rems(0.75))
            .border_1()
            .cursor_pointer()
            .when(is_disabled && !focused, |d| d.opacity(0.62))
            .map(|d| {
                if focused {
                    d.bg(c.primary.opacity(if is_dark { 0.22 } else { 0.15 }))
                        .border_color(c.primary.opacity(0.85))
                        .font_bold()
                        .text_color(c.foreground)
                } else if is_steam_apply {
                    d.bg(c.primary.opacity(if is_dark { 0.12 } else { 0.08 }))
                        .border_color(c.primary.opacity(0.42))
                        .font_semibold()
                        .text_color(c.foreground)
                        .hover(|s| s.bg(c.primary.opacity(0.20)))
                } else {
                    d.bg(c.foreground.opacity(if is_dark { 0.03 } else { 0.02 }))
                        .border_color(gpui_kit::transparent_black())
                        .text_color(c.foreground.opacity(0.9))
                        .hover(|s| s.bg(c.foreground.opacity(0.08)))
                }
            })
            .child(label_el)
            .child(control_el)
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(st) = this.perf_studio.as_mut() {
                    st.ix = ix;
                }
                this.perf_studio_apply_row(row_click.clone(), 1, cx);
                this.focus.focus(window, cx);
            }))
            .into_any_element()
    }
}
