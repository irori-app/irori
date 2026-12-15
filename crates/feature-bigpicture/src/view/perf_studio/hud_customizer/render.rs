//! 2-column 10-foot renderer for `Overlay::HudCustomizer`.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rems,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::fade_in;

use super::super::preview::render_hud_preview_stage;
use super::super::{hud_preset_desc, hud_preset_label};
use super::{HudControl, HudCustomRow, active_hud_metric_count, hud_row_control};
use crate::gamepad::GamepadInput;
use crate::layout::Metrics;
use crate::view::glyphs::{active_kind, glyph};
use crate::view::page::PageLayout;
use crate::view::{BigPictureView, Colors};

fn render_mini_switch(on: bool, c: Colors) -> AnyElement {
    let track_bg = if on {
        c.primary
    } else {
        c.foreground.opacity(0.16)
    };
    h_flex()
        .flex_shrink_0()
        .w(rems(2.35))
        .h(rems(1.25))
        .p(px(2.5))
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
                .size(rems(0.9))
                .rounded_full()
                .bg(gpui_kit::white())
                .shadow_sm(),
        )
        .into_any_element()
}

impl BigPictureView {
    pub(crate) fn render_hud_customizer(
        &self,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(st) = self.hud_customizer.as_ref() else {
            return div().into_any_element();
        };
        let snap = self.perf_snapshot(cx);
        let p = &snap.hud_profile;
        let is_dark = c.background.l < 0.5;
        let reduce_t = irori_ui::theme::reduce_transparency(cx);
        let modal_bg = if reduce_t {
            c.popover
        } else {
            c.popover.opacity(if is_dark { 0.94 } else { 0.97 })
        };
        let kind = active_kind(cx);
        let rows = HudCustomRow::visible(p.orientation);
        let row_count = rows.len();
        let active_ix = st.ix.min(row_count.saturating_sub(1));
        let metric_count = active_hud_metric_count(p);
        let is_wide = PageLayout::of(m.width) == PageLayout::Wide;

        let list_children: Vec<AnyElement> =
            rows.into_iter()
                .enumerate()
                .map(|(ix, row)| {
                    let focused = ix == active_ix;
                    let ctrl = hud_row_control(row, p);
                    let section_el = row.section_header().map(|key| {
                        div()
                            .px_1()
                            .pt(if ix == 0 { rems(0.1) } else { rems(0.6) })
                            .pb_0p5()
                            .text_xs()
                            .font_bold()
                            .text_color(c.primary.opacity(0.88))
                            .child(SharedString::from(t(key).to_uppercase()))
                            .into_any_element()
                    });

                    let right_el: AnyElement = match ctrl {
                        HudControl::Toggle(on) => render_mini_switch(on, c),
                        HudControl::Stepper(val) => h_flex()
                            .flex_shrink_0()
                            .px_2p5()
                            .py_1()
                            .gap_1p5()
                            .items_center()
                            .rounded(rems(0.5))
                            .bg(c.foreground.opacity(0.09))
                            .border_1()
                            .border_color(if focused {
                                c.primary.opacity(0.55)
                            } else {
                                c.foreground.opacity(0.14)
                            })
                            .text_xs()
                            .font_semibold()
                            .text_color(c.foreground)
                            .child(val)
                            .child(
                                Icon::new(IconName::ChevronDown)
                                    .xsmall()
                                    .text_color(c.muted_foreground),
                            )
                            .into_any_element(),
                    };

                    let row_el = h_flex()
                        .id(("bp-hud-row", ix))
                        .role(Role::MenuItem)
                        .aria_selected(focused)
                        .w_full()
                        .flex_shrink_0()
                        .px_3p5()
                        .py_2p5()
                        .gap_3()
                        .items_center()
                        .rounded(rems(0.75))
                        .border_2()
                        .cursor_pointer()
                        .map(|d| {
                            if focused {
                                d.bg(c.primary.opacity(if is_dark { 0.16 } else { 0.14 }))
                                    .border_color(c.primary)
                            } else {
                                d.bg(c.foreground.opacity(if is_dark { 0.04 } else { 0.03 }))
                                    .border_color(c.foreground.opacity(0.08))
                                    .hover(|s| s.bg(c.foreground.opacity(0.09)))
                            }
                        })
                        .child(Icon::new(row.icon()).small().flex_shrink_0().text_color(
                            if focused {
                                c.primary
                            } else {
                                c.muted_foreground
                            },
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .font_semibold()
                                .text_color(c.foreground)
                                .child(row.label()),
                        )
                        .child(right_el)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(s) = this.hud_customizer.as_mut() {
                                s.ix = ix;
                            }
                            this.activate_hud_custom_row(row, cx);
                            this.focus.focus(window, cx);
                        }))
                        .into_any_element();

                    let is_last = ix + 1 == row_count;
                    if section_el.is_some() || is_last {
                        v_flex()
                            .w_full()
                            .flex_shrink_0()
                            .gap_1p5()
                            .when(is_last, |d| d.pb_4())
                            .when_some(section_el, |d, s| d.child(s))
                            .child(row_el)
                            .into_any_element()
                    } else {
                        row_el
                    }
                })
                .collect();

        let preset_bar = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .p_2p5()
            .rounded(rems(0.75))
            .bg(c.foreground.opacity(0.05))
            .border_1()
            .border_color(c.foreground.opacity(0.10))
            .child(
                h_flex()
                    .id("bp-hud-preset-prev")
                    .px_2()
                    .py_1()
                    .gap_1()
                    .items_center()
                    .rounded_full()
                    .bg(c.foreground.opacity(0.08))
                    .cursor_pointer()
                    .hover(|s| s.bg(c.foreground.opacity(0.15)))
                    .child(glyph(GamepadInput::PrevPage, kind, c, cx))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.step_hud_customizer_preset(-1, cx);
                        this.focus.focus(window, cx);
                    })),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_bold()
                            .text_color(c.primary)
                            .truncate()
                            .child(hud_preset_label(p.preset)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(c.muted_foreground)
                            .truncate()
                            .child(hud_preset_desc(p.preset)),
                    ),
            )
            .child(
                h_flex()
                    .id("bp-hud-preset-next")
                    .px_2()
                    .py_1()
                    .gap_1()
                    .items_center()
                    .rounded_full()
                    .bg(c.foreground.opacity(0.08))
                    .cursor_pointer()
                    .hover(|s| s.bg(c.foreground.opacity(0.15)))
                    .child(glyph(GamepadInput::NextPage, kind, c, cx))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.step_hud_customizer_preset(1, cx);
                        this.focus.focus(window, cx);
                    })),
            );

        let preview_col = v_flex()
            .when(is_wide, |d| d.w(rems(25.0)).flex_shrink_0())
            .when(!is_wide, |d| d.w_full().flex_shrink_0())
            .gap_3()
            .p_3p5()
            .rounded(rems(0.95))
            .bg(c.background.opacity(if is_dark { 0.45 } else { 0.65 }))
            .border_1()
            .border_color(c.foreground.opacity(0.09))
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .text_xs()
                            .font_bold()
                            .text_color(c.muted_foreground)
                            .child(Icon::new(IconName::Monitor).xsmall().text_color(c.primary))
                            .child(SharedString::from(
                                t("bigpicture.perf.preview").to_uppercase(),
                            )),
                    )
                    .child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(c.primary.opacity(0.15))
                            .text_xs()
                            .font_semibold()
                            .text_color(c.primary)
                            .child(t_args(
                                "bigpicture.perf.hud_metric_count",
                                &[("count", &metric_count.to_string())],
                            )),
                    ),
            )
            .child(preset_bar)
            .child(render_hud_preview_stage(
                &snap,
                c,
                is_dark,
                if is_wide { 14.5 } else { 9.5 },
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(c.muted_foreground)
                    .child(t("bigpicture.perf.hud_custom_note")),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(c.muted_foreground.opacity(0.8))
                    .child(t("bigpicture.perf.live_reload_note")),
            );

        let list_col = v_flex()
            .id("bp-hud-customizer-scroll")
            .track_scroll(&st.scroll)
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .overflow_y_scroll()
            .gap_1p5()
            .pr_1p5()
            .children(list_children);

        let header = h_flex()
            .w_full()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .gap_3()
            .pb_2p5()
            .border_b_1()
            .border_color(c.foreground.opacity(0.09))
            .child(
                h_flex()
                    .items_center()
                    .gap_2p5()
                    .min_w_0()
                    .child(
                        Icon::new(IconName::SlidersHorizontal)
                            .small()
                            .text_color(c.primary),
                    )
                    .child(
                        div()
                            .text_xl()
                            .font_extrabold()
                            .text_color(c.foreground)
                            .truncate()
                            .child(t("bigpicture.perf.customize_hud")),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .child(
                        h_flex()
                            .id("bp-hud-custom-reset")
                            .px_3()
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
                            .text_color(c.foreground)
                            .child(glyph(GamepadInput::Alt, kind, c, cx))
                            .child(t("bigpicture.perf.reset"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.reset_hud_customizer(cx);
                                this.focus.focus(window, cx);
                            })),
                    )
                    .child(
                        h_flex()
                            .id("bp-hud-custom-done")
                            .px_3()
                            .py_1()
                            .gap_1p5()
                            .items_center()
                            .rounded_full()
                            .bg(c.primary)
                            .text_color(c.primary_foreground)
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.9))
                            .text_xs()
                            .font_bold()
                            .child(glyph(GamepadInput::Back, kind, c, cx))
                            .child(t("bigpicture.hint.done"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_hud_customizer(cx);
                                this.focus.focus(window, cx);
                            })),
                    ),
            );

        let body: AnyElement = if is_wide {
            h_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .gap_4()
                .items_stretch()
                .child(list_col)
                .child(preview_col)
                .into_any_element()
        } else {
            v_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .gap_3()
                .child(preview_col)
                .child(list_col)
                .into_any_element()
        };

        let modal_w = (m.width * 0.86).clamp(44.0, 68.0).min(m.width - 2.0);
        let modal_h = (m.height * 0.84).clamp(24.0, 42.0).min(m.height - 4.0);

        let modal = v_flex()
            .id("bp-hud-customizer-modal")
            .role(Role::Dialog)
            .aria_label(t("bigpicture.perf.customize_hud"))
            .w(rems(modal_w))
            .h(rems(modal_h))
            .p_5()
            .gap_3()
            .rounded(rems(1.15))
            .bg(modal_bg)
            .border_1()
            .border_color(c.foreground.opacity(0.14))
            .shadow_2xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(header)
            .child(body);

        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(fade_in("bp-hud-customizer-fade", modal))
            .into_any_element()
    }
}
