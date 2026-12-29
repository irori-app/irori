//! Responsive frame shared by the Appearance and Packs panes.
use crate::{Colors, editor_draft::EditorPane, layout::Metrics, tab_rail::bp_modal_surface};
use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role, Styled as _,
    div, linear_color_stop, linear_gradient, rems,
};
use irori_ui::i18n::t;

/// Width of the editor sheet, in rem.
const SHEET_W: f32 = 32.5;
/// Expanded width when browsing the embedded Big Picture Packs panel, in rem.
const PACKS_SHEET_W: f32 = 42.0;
/// Reserve the same title height in the sheet and its scroll calculation.
fn appearance_header(c: Colors, title_h: f32, position: Option<(usize, usize)>) -> AnyElement {
    v_flex()
        .w_full()
        .h(rems(title_h))
        .flex_shrink_0()
        .justify_center()
        .gap_1()
        .px_2()
        .child(
            h_flex()
                .gap_2p5()
                .items_center()
                .child(
                    Icon::new(IconName::Palette)
                        .size(rems(1.48))
                        .text_color(c.primary)
                        .flex_shrink_0(),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_2xl()
                        .font_extrabold()
                        .child(t("bigpicture.editor.title")),
                )
                .when_some(position, |d, (index, total)| {
                    d.child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(c.foreground)
                            .px_2p5()
                            .py_1()
                            .rounded_full()
                            .bg(c.foreground.opacity(0.08))
                            .child(format!("{index:02} / {total:02}")),
                    )
                }),
        )
        .when(title_h > 4., |d| {
            d.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(c.muted_foreground)
                    .child(t("bigpicture.editor.subtitle")),
            )
        })
        .into_any_element()
}

pub struct AppearanceSheet {
    width: f32,
    inset: f32,
    hints: f32,
    title_h: f32,
    pub row_h: f32,
    pub list_h: f32,
}
impl AppearanceSheet {
    pub fn new(
        m: Metrics,
        pane: EditorPane,
        show_packs_tab: bool,
        count: usize,
        pixels_per_rem: f32,
    ) -> Self {
        let inset = if m.compact { 0.55 } else { 1.0 };
        let width = if pane == EditorPane::Packs {
            PACKS_SHEET_W.min(m.width * 0.85)
        } else {
            (m.width * 0.6).clamp(24., SHEET_W)
        }
        .min((m.width - 2. * inset).max(1.));
        let title_h = if m.compact || width < 28. { 3.6 } else { 5.0 };
        let pane_bar_h = if show_packs_tab {
            super::PANE_BAR_H
        } else {
            0.0
        };
        // Reserve the padding and border first, then fit only whole targets.
        let available = (m.height - 2. * inset - m.hints - title_h - pane_bar_h - 1.).max(3.65);
        let (min_row, max_row) = if width < 28. {
            (3.65, 4.1)
        } else {
            (2.72, 3.42)
        };
        let visible = (available / min_row).floor().min(count as f32).max(1.);
        // Each child is snapped independently. Quantize once so the last
        // target and the scroll extent use exactly the same physical pixels.
        let scale = pixels_per_rem.max(1.);
        let row_h = ((available / visible).min(max_row) * scale).floor() / scale;
        let list_h = visible * row_h;
        let spare = if pane == EditorPane::Settings {
            (available - list_h).max(0.)
        } else {
            0.
        };

        Self {
            width,
            inset,
            hints: m.hints + spare,
            title_h,
            row_h,
            list_h,
        }
    }
    pub fn render(
        self,
        c: Colors,
        position: Option<(usize, usize)>,
        pane_switcher: Option<AnyElement>,
        body: AnyElement,
        cx: &App,
    ) -> AnyElement {
        let Self {
            width,
            inset,
            title_h,
            ..
        } = self;
        let sheet = v_flex()
            .id("bp-editor")
            .role(Role::Dialog)
            .aria_label(t("bigpicture.editor.title"))
            .absolute()
            .top(rems(inset))
            .bottom(rems(self.hints + inset))
            .right(rems(inset))
            .w(rems(width))
            .px_3()
            .pb_3()
            .bg(bp_modal_surface(c, 0.975, 0.99, cx))
            .border_1()
            .rounded_2xl()
            .overflow_hidden()
            .border_color(c.border)
            .shadow_2xl()
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .right_0()
                    .h(rems(title_h))
                    .bg(linear_gradient(
                        105.,
                        linear_color_stop(c.primary.opacity(0.13), 0.),
                        linear_color_stop(c.primary.opacity(0.), 1.),
                    )),
            )
            .child(appearance_header(c, title_h, position))
            .when_some(pane_switcher, |col, tabs| col.child(tabs))
            .child(body);
        if irori_ui::style::reduce_motion(cx) {
            sheet.into_any_element()
        } else {
            irori_ui::motion::right_sheet_in("bp-editor-in", sheet, inset)
        }
    }
}
