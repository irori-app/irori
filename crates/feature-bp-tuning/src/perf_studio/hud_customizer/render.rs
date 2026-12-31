//! 2-column 10-foot renderer for `Overlay::HudCustomizer`.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::fade_in;

use super::super::preview::render_hud_preview_stage;
use super::super::{hud_preset_desc, hud_preset_label};
use super::{HudControl, HudCustomRow, active_hud_metric_count, hud_row_control};
use crate::BpTuningView;
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::glyphs::{active_kind, glyph};
use irori_ui_bigpicture::layout::Metrics;
use irori_ui_bigpicture::row_helpers::{
    bp_glyph_btn, bp_h_box, bp_muted_xs, bp_subtext, bp_title, bp_trunc, bp_v_box,
};
use irori_ui_bigpicture::tab_rail::{
    bp_header_pill_btn, bp_icon_cap, bp_modal_surface, bp_pill, bp_section_cap, bp_stepper_control,
    bp_toggle_switch,
};
use irori_ui_bigpicture::types::PageLayout;

impl BpTuningView {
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
        let kind = active_kind(cx);
        let rows = HudCustomRow::visible(p.orientation);
        let row_count = rows.len();
        let active_ix = st.ix.min(row_count.saturating_sub(1));
        let metric_count = active_hud_metric_count(p).to_string();
        let heading = bp_icon_cap(IconName::Monitor, t("bigpicture.perf.preview"), c);
        let is_wide = PageLayout::of(m.width) == PageLayout::Wide;

        let list_children: Vec<AnyElement> =
            rows.into_iter()
                .enumerate()
                .map(|(ix, row)| {
                    let focused = ix == active_ix;
                    let section_el = row.section_header().map(|key| {
                        bp_section_cap(t(key), c.primary.opacity(0.88))
                            .px_1()
                            .pt(if ix == 0 { rems(0.1) } else { rems(0.6) })
                            .pb_0p5()
                            .into_any_element()
                    });
                    let right_el = match hud_row_control(row, p) {
                        HudControl::Toggle(on) => bp_toggle_switch(on, false, c),
                        HudControl::Stepper(val) => bp_stepper_control(val, None, focused, c),
                    };

                    let (bg, bd) = if focused {
                        (
                            c.primary.opacity(if is_dark { 0.16 } else { 0.14 }),
                            c.primary,
                        )
                    } else {
                        (
                            c.foreground.opacity(if is_dark { 0.04 } else { 0.03 }),
                            c.foreground.opacity(0.08),
                        )
                    };
                    let row_el = bp_h_box(0.75, bg, bd)
                        .id(("bp-hud-row", ix))
                        .role(Role::MenuItem)
                        .aria_selected(focused)
                        .flex_shrink_0()
                        .px_3p5()
                        .py_2p5()
                        .gap_3()
                        .border_2()
                        .cursor_pointer()
                        .when(!focused, |d| d.hover(|s| s.bg(c.foreground.opacity(0.09))))
                        .child(Icon::new(row.icon()).small().flex_shrink_0().text_color(
                            if focused {
                                c.primary
                            } else {
                                c.muted_foreground
                            },
                        ))
                        .child(
                            bp_trunc(row.label(), c.foreground)
                                .text_sm()
                                .font_semibold(),
                        )
                        .child(right_el)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(s) = this.hud_customizer.as_mut() {
                                s.ix = ix;
                            }
                            this.activate_hud_custom_row(row, cx);
                            this.refocus(window, cx);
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

        let preset_step = |id: &'static str, input: GamepadInput, delta: isize| {
            h_flex()
                .id(id)
                .px_2()
                .py_1()
                .gap_1()
                .items_center()
                .rounded_full()
                .bg(c.foreground.opacity(0.08))
                .cursor_pointer()
                .hover(|s| s.bg(c.foreground.opacity(0.15)))
                .child(glyph(input, kind, c, cx))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.step_hud_customizer_preset(delta, cx);
                    this.refocus(window, cx);
                }))
        };
        let preset_bar = bp_h_box(0.75, c.foreground.opacity(0.05), c.foreground.opacity(0.10))
            .justify_between()
            .gap_2()
            .p_2p5()
            .child(preset_step(
                "bp-hud-preset-prev",
                GamepadInput::PrevPage,
                -1,
            ))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_0p5()
                    .child(
                        bp_subtext(hud_preset_label(p.preset), c.primary)
                            .text_sm()
                            .font_bold(),
                    )
                    .child(bp_subtext(hud_preset_desc(p.preset), c.muted_foreground)),
            )
            .child(preset_step("bp-hud-preset-next", GamepadInput::NextPage, 1));

        let preview_col = bp_v_box(
            0.95,
            c.background.opacity(if is_dark { 0.45 } else { 0.65 }),
            c.foreground.opacity(0.09),
        )
        .flex_shrink_0()
        .map(|d| if is_wide { d.w(rems(25.0)) } else { d.w_full() })
        .gap_3()
        .p_3p5()
        .child(
            h_flex()
                .w_full()
                .justify_between()
                .items_center()
                .child(heading)
                .child(bp_pill(
                    t_args(
                        "bigpicture.perf.hud_metric_count",
                        &[("count", &metric_count)],
                    ),
                    c.primary,
                )),
        )
        .child(preset_bar)
        .child(render_hud_preview_stage(
            &snap,
            c,
            self.perf_studio.as_ref().and_then(|st| st.scope.game_id()),
            if is_wide { 14.5 } else { 9.5 },
            cx,
        ))
        .child(bp_muted_xs(t("bigpicture.perf.hud_custom_note"), c))
        .child(
            bp_muted_xs(t("bigpicture.perf.live_reload_note"), c)
                .text_color(c.muted_foreground.opacity(0.8)),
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
                    .child(bp_title(t("bigpicture.perf.customize_hud"), c).truncate()),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .child(bp_header_pill_btn(
                        "bp-hud-custom-reset",
                        None,
                        Some(t("bigpicture.perf.reset")),
                        Some(glyph(GamepadInput::Alt, kind, c, cx)),
                        c,
                        Box::new(cx.listener(|this, _, window, cx| {
                            this.reset_hud_customizer(cx);
                            this.refocus(window, cx);
                        })),
                    ))
                    .child(bp_glyph_btn(
                        "bp-hud-custom-done",
                        glyph(GamepadInput::Back, kind, c, cx),
                        t("bigpicture.hint.done"),
                        true,
                        c,
                        Box::new(cx.listener(|this, _, window, cx| {
                            this.close_hud_customizer(cx);
                            this.refocus(window, cx);
                        })),
                    )),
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
        let modal = bp_v_box(
            1.15,
            bp_modal_surface(c, 0.94, 0.97, cx),
            c.foreground.opacity(0.14),
        )
        .id("bp-hud-customizer-modal")
        .role(Role::Dialog)
        .aria_label(t("bigpicture.perf.customize_hud"))
        .w(rems(modal_w))
        .h(rems(modal_h))
        .p_5()
        .gap_3()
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
