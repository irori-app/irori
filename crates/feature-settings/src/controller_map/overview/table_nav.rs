//! Inline navigation remap picker dock, slim stage footer, and binding
//! assignment helper for `Settings -> Controller -> Overview`.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement as _, SharedString, Styled as _, div,
};
use irori_bigpicture::gamepad::bindings::{ButtonMap, REBINDABLE};
use irori_bigpicture::gamepad::{ControllerKind, GamepadInput, PadButton};
use irori_ui::i18n::{t, t_args};

use crate::widgets::CAPSULE_RADIUS;

use super::super::{ButtonMapPanel, Job};
use super::diagram_stage::stage_hairline_color;
use super::*;

impl ButtonMapPanel {
    /// Render the inline remap picker dock (when a navigation binding is being
    /// edited) plus the slim status footer at the bottom of the Overview stage.
    pub(super) fn render_overview_dock_and_footer(
        &self,
        rows: &'static [NavBindingRow],
        map: &ButtonMap,
        actual: ControllerKind,
        shown: ControllerKind,
        has_controller: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (fg, muted_fg, primary, success, muted_bg) = {
            let theme = cx.theme();
            (
                theme.foreground,
                theme.muted_foreground,
                theme.primary,
                theme.success,
                theme.muted,
            )
        };
        let border = stage_hairline_color(cx);

        let edit_dock = self.editing_nav_input.map(|editing_input| {
            let job_label: SharedString = rows
                .iter()
                .find(|r| r.job == Job::Input(editing_input))
                .map(|r| t(r.label_key))
                .unwrap_or_default();
            let current_btn = map.button_for(editing_input, actual);
            let picks = REBINDABLE.into_iter().enumerate().map(|(ix, btn)| {
                let selected = current_btn == Some(btn);
                Button::new(("overview-nav-pick", ix))
                    .debug_selector(move || format!("overview-nav-pick-{}", btn.id()))
                    .when(selected, |b| b.primary())
                    .when(!selected, |b| b.outline())
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .label(shown.button_label(btn))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.assign_nav_and_stop(editing_input, btn, actual, window, cx);
                    }))
            });

            h_flex()
                .debug_selector(|| "overview-remap-dock".into())
                .w_full()
                .min_w_0()
                .px_3p5()
                .py_2p5()
                .gap_2p5()
                .flex_wrap()
                .items_center()
                .justify_between()
                .border_t_1()
                .border_color(primary.opacity(0.45))
                .bg(primary.opacity(0.10))
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .min_w_0()
                        .child(div().size_2().flex_shrink_0().rounded_full().bg(primary))
                        .child(
                            div()
                                .min_w_0()
                                .text_xs()
                                .font_semibold()
                                .text_color(fg)
                                .child(t_args(
                                    "settings.controller_map.overview.remapping_short",
                                    &[("job", job_label.as_ref())],
                                )),
                        ),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .flex_wrap()
                        .items_center()
                        .children(picks)
                        .child(
                            Button::new("overview-nav-cancel")
                                .debug_selector(|| "overview-nav-cancel".into())
                                .ghost()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .label(t("settings.common.cancel"))
                                .on_click(cx.listener(|this, _, _, cx| this.stop_editing(cx))),
                        ),
                )
        });

        let footer_text = if has_controller {
            t("settings.controller_map.overview.connected_hint")
        } else {
            t("settings.controller_map.overview.click_to_remap_hint")
        };

        let footer = h_flex()
            .debug_selector(|| "overview-stage-footer".into())
            .w_full()
            .min_w_0()
            .px_3p5()
            .py_2()
            .gap_2()
            .items_center()
            .border_t_1()
            .border_color(border)
            .bg(muted_bg.opacity(0.65))
            .when(has_controller, |row| {
                row.child(div().size_2().flex_shrink_0().rounded_full().bg(success))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(muted_fg)
                    .child(footer_text),
            );

        v_flex()
            .w_full()
            .min_w_0()
            .children(edit_dock)
            .child(footer)
            .into_any_element()
    }
}

pub(super) fn assign_nav_button(
    input: GamepadInput,
    button: PadButton,
    actual: ControllerKind,
    window: &mut gpui_kit::Window,
    cx: &mut App,
) {
    let prefs = ButtonMapPanel::prefs(cx);
    match ButtonMap::assigning(&prefs, input, button, actual) {
        Some(next) => ButtonMapPanel::save(next, cx),
        None => window.push_notification(
            Notification::error(t("settings.controller_map.stranded"))
                .title(t("settings.controller_map.not_changed")),
            cx,
        ),
    }
}
