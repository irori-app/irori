//! Sequential 17-button physical controller calibration spotlight modal.
//!
//! Opens a centered modal over a dimmed backdrop where the controller diagram
//! rises into focus, blinks the expected button (switching automatically to a
//! top-edge view for L1/L2/R1/R2), locks all controller navigation via raw
//! [`gamepad::ButtonCapture`], auto-advances after a brief confirmation beat,
//! blocks duplicate physical assignments, and finishes with an atomic review
//! and save screen.

#[path = "wizard_stage.rs"]
mod stage;

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Task, Window, div, rems,
};
use irori_bigpicture::gamepad::bindings::{ButtonMap, CALIBRATION_ORDER};
use irori_bigpicture::gamepad::{self, ControllerInfo, ControllerKind, PadButton};
use irori_ui::art::LruImageCache;
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::{ButtonMapPanel, guide_label, is_round_button, render_keycap};

/// Brief confirmation beat before advancing to the next button (ignores bounce).
pub(super) const ADVANCE_DELAY: Duration = Duration::from_millis(160);

/// Whether `button` is shown on the top-edge shoulder/trigger controller view.
pub(crate) fn is_top_view_button(button: PadButton) -> bool {
    matches!(
        button,
        PadButton::LeftShoulder
            | PadButton::LeftTrigger
            | PadButton::RightShoulder
            | PadButton::RightTrigger
    )
}

/// Short keycap label for any of the 17 calibrated buttons.
pub(super) fn calibration_cap_label(button: PadButton, shown: ControllerKind) -> SharedString {
    match button {
        PadButton::DPadUp => "↑".into(),
        PadButton::DPadDown => "↓".into(),
        PadButton::DPadLeft => "←".into(),
        PadButton::DPadRight => "→".into(),
        PadButton::Guide => guide_label(shown).into(),
        other => shown.button_label(other).into(),
    }
}

/// Descriptive button name shown in prompts and duplicate warnings.
pub(super) fn calibration_button_name(button: PadButton, shown: ControllerKind) -> SharedString {
    match button {
        PadButton::DPadUp => t("settings.controller_map.wizard.button.dpad_up"),
        PadButton::DPadDown => t("settings.controller_map.wizard.button.dpad_down"),
        PadButton::DPadLeft => t("settings.controller_map.wizard.button.dpad_left"),
        PadButton::DPadRight => t("settings.controller_map.wizard.button.dpad_right"),
        PadButton::LeftStickClick => t_args(
            "settings.controller_map.wizard.button.left_stick_click",
            &[("label", shown.button_label(button))],
        ),
        PadButton::RightStickClick => t_args(
            "settings.controller_map.wizard.button.right_stick_click",
            &[("label", shown.button_label(button))],
        ),
        PadButton::Guide => guide_label(shown).into(),
        other => shown.button_label(other).into(),
    }
}

/// Open the centered spotlight calibration modal for `target`.
pub(crate) fn open_calibration_wizard(
    target: ControllerInfo,
    window: &mut Window,
    cx: &mut App,
) -> Entity<CalibrationWizard> {
    let view = cx.new(|cx| CalibrationWizard::new(target, window, cx));
    let width = window.rem_size() * 44.0;
    let on_close_view = view.downgrade();
    let dialog_view = view.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        let on_close_view = on_close_view.clone();
        dialog
            .w(width)
            .overlay(true)
            .overlay_closable(false)
            .keyboard(true)
            .on_close(move |_, _, cx| {
                let _ = on_close_view.update(cx, |this, cx| this.release_capture(cx));
            })
            .child(dialog_view.clone())
    });
    view
}

/// Interactive sequential 17-button calibration wizard hosted inside a dialog.
pub(crate) struct CalibrationWizard {
    target: ControllerInfo,
    step: usize,
    assignments: [Option<PadButton>; CALIBRATION_ORDER.len()],
    warning: Option<SharedString>,
    confirmed: Option<(usize, PadButton)>,
    advance_task: Option<Task<()>>,
    capture: Option<gamepad::ButtonCapture>,
    images: Entity<LruImageCache>,
    _subscriptions: Vec<Subscription>,
}

impl CalibrationWizard {
    pub(crate) fn new(target: ControllerInfo, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        let handle = window.window_handle();
        let view = cx.entity().downgrade();
        let capture = gamepad::capture_buttons_raw(cx, move |button, _, _, cx| {
            let _ = handle.update(cx, |_, _, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.on_raw_button(button, cx);
                });
            });
        });
        let mut subscriptions = vec![cx.observe(&settings, |_, _, cx| cx.notify())];
        if let Some(nav) = cx.try_global::<irori_ui::nav::NavigatorHandle>() {
            let nav = nav.0.clone();
            subscriptions.push(cx.observe(&nav, |this, _, cx| this.release_capture(cx)));
        }
        Self {
            target,
            step: 0,
            assignments: [None; CALIBRATION_ORDER.len()],
            warning: None,
            confirmed: None,
            advance_task: None,
            capture: Some(capture),
            images: LruImageCache::new(8, cx),
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn release_capture(&mut self, cx: &mut Context<Self>) {
        self.advance_task = None;
        if self.capture.take().is_some() {
            cx.notify();
        }
    }

    #[cfg(test)]
    pub(crate) fn current_step(&self) -> usize {
        self.step
    }

    pub(crate) fn current_target(&self) -> Option<PadButton> {
        CALIBRATION_ORDER.get(self.step).copied()
    }

    pub(crate) fn is_review(&self) -> bool {
        self.step >= CALIBRATION_ORDER.len()
    }

    #[cfg(test)]
    pub(crate) fn warning(&self) -> Option<&SharedString> {
        self.warning.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn is_showing_top_view(&self) -> bool {
        self.current_target().is_some_and(is_top_view_button)
    }

    fn shown_kind(&self, cx: &App) -> ControllerKind {
        let map = ButtonMap::from_prefs(&ButtonMapPanel::prefs(cx));
        map.display_kind(self.target.kind)
    }

    pub(crate) fn on_raw_button(&mut self, physical: PadButton, cx: &mut Context<Self>) {
        if self.is_review() || self.confirmed.is_some() {
            return;
        }
        let shown = self.shown_kind(cx);
        if let Some(existing) = self
            .assignments
            .iter()
            .enumerate()
            .find_map(|(ix, slot)| (ix != self.step && *slot == Some(physical)).then_some(ix))
        {
            if let Some(&other_btn) = CALIBRATION_ORDER.get(existing) {
                self.warning = Some(t_args(
                    "settings.controller_map.wizard.duplicate",
                    &[("button", calibration_button_name(other_btn, shown).as_ref())],
                ));
                cx.notify();
            }
            return;
        }

        if let Some(slot) = self.assignments.get_mut(self.step) {
            *slot = Some(physical);
        }
        self.warning = None;
        let step_now = self.step;
        self.confirmed = Some((step_now, physical));
        self.advance_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ADVANCE_DELAY).await;
            let _ = this.update(cx, |this, cx| this.finish_advance(step_now, cx));
        }));
        cx.notify();
    }

    fn finish_advance(&mut self, expected_step: usize, cx: &mut Context<Self>) {
        self.advance_task = None;
        if self.step == expected_step {
            self.confirmed = None;
            self.step = (self.step + 1).min(CALIBRATION_ORDER.len());
            cx.notify();
        }
    }

    pub(crate) fn go_back(&mut self, cx: &mut Context<Self>) {
        self.advance_task = None;
        self.confirmed = None;
        self.warning = None;
        if self.step > 0 {
            self.step -= 1;
        }
        cx.notify();
    }

    pub(crate) fn skip_step(&mut self, cx: &mut Context<Self>) {
        self.advance_task = None;
        self.confirmed = None;
        self.warning = None;
        if let Some(slot) = self.assignments.get_mut(self.step) {
            *slot = None;
        }
        if self.step < CALIBRATION_ORDER.len() {
            self.step += 1;
        }
        cx.notify();
    }

    pub(crate) fn jump_to_step(&mut self, index: usize, cx: &mut Context<Self>) {
        self.advance_task = None;
        self.confirmed = None;
        self.warning = None;
        self.step = index.min(CALIBRATION_ORDER.len());
        cx.notify();
    }

    pub(crate) fn start_over(&mut self, cx: &mut Context<Self>) {
        self.advance_task = None;
        self.confirmed = None;
        self.warning = None;
        self.assignments = [None; CALIBRATION_ORDER.len()];
        self.step = 0;
        cx.notify();
    }

    pub(crate) fn save_and_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pairs: Vec<(PadButton, PadButton)> = CALIBRATION_ORDER
            .iter()
            .zip(self.assignments.iter())
            .filter_map(|(&logical, physical)| physical.map(|p| (p, logical)))
            .collect();
        let prefs = ButtonMapPanel::prefs(cx);
        let next = ButtonMap::saving_calibration(&prefs, &self.target.identity(), &pairs);
        backend(cx).settings.update_app(|s| s.controller = next);
        self.release_capture(cx);
        window.close_dialog(cx);
        window.push_notification(
            Notification::success(t_args(
                "settings.controller_map.wizard.saved_toast",
                &[("controller", self.target.name.as_str())],
            )),
            cx,
        );
    }

    pub(crate) fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.release_capture(cx);
        window.close_dialog(cx);
    }

    fn render_progress_strip(&self, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let (primary, success, muted, border) =
            (theme.primary, theme.success, theme.muted, theme.border);
        CALIBRATION_ORDER
            .iter()
            .enumerate()
            .fold(h_flex().w_full().gap_1().items_center(), |row, (ix, _)| {
                let assigned = self.assignments.get(ix).copied().flatten().is_some();
                let color = if ix == self.step {
                    primary
                } else if assigned {
                    success.opacity(0.85)
                } else if ix < self.step {
                    border
                } else {
                    muted
                };
                row.child(div().flex_1().h(rems(0.3)).rounded_full().bg(color))
            })
            .into_any_element()
    }

    fn render_capturing(&self, target_btn: PadButton, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (fg_main, fg_muted, success, warning_color, border, bg, radius) = (
            theme.foreground,
            theme.muted_foreground,
            theme.success,
            theme.warning,
            theme.border,
            theme.background,
            theme.radius,
        );
        let shown = self.shown_kind(cx);
        let target_name = calibration_button_name(target_btn, shown);
        let target_cap = calibration_cap_label(target_btn, shown);

        let prompt_line = if let Some((_, captured)) = self.confirmed {
            let captured_name = calibration_button_name(captured, shown);
            h_flex()
                .gap_2()
                .items_center()
                .justify_center()
                .child(Icon::new(IconName::CircleCheck).small().text_color(success))
                .child(
                    div()
                        .text_base()
                        .font_semibold()
                        .text_color(success)
                        .child(t_args(
                            "settings.controller_map.wizard.captured",
                            &[("button", captured_name.as_ref())],
                        )),
                )
                .into_any_element()
        } else {
            h_flex()
                .gap_2p5()
                .items_center()
                .justify_center()
                .child(render_keycap(
                    target_cap,
                    is_round_button(target_btn),
                    true,
                    cx,
                ))
                .child(
                    div()
                        .text_base()
                        .font_semibold()
                        .text_color(fg_main)
                        .child(t_args(
                            "settings.controller_map.wizard.press_prompt",
                            &[("button", target_name.as_ref())],
                        )),
                )
                .into_any_element()
        };

        let warning_banner = self.warning.as_ref().map(|msg| {
            h_flex()
                .w_full()
                .px_3()
                .py_2()
                .gap_2()
                .items_center()
                .rounded(radius)
                .bg(warning_color.opacity(0.14))
                .border_1()
                .border_color(warning_color.opacity(0.5))
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .small()
                        .text_color(warning_color),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(fg_main)
                        .child(msg.clone()),
                )
        });

        let footer = h_flex()
            .w_full()
            .pt_2()
            .border_t_1()
            .border_color(border)
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("wizard-back")
                            .outline()
                            .small()
                            .disabled(self.step == 0)
                            .label(t("settings.controller_map.wizard.back"))
                            .on_click(cx.listener(|this, _, _, cx| this.go_back(cx))),
                    )
                    .child(
                        Button::new("wizard-skip")
                            .ghost()
                            .small()
                            .label(t("settings.controller_map.wizard.skip"))
                            .on_click(cx.listener(|this, _, _, cx| this.skip_step(cx))),
                    ),
            )
            .child(
                Button::new("wizard-cancel")
                    .ghost()
                    .small()
                    .label(t("settings.controller_map.wizard.cancel"))
                    .on_click(cx.listener(|this, _, window, cx| this.cancel(window, cx))),
            );

        v_flex()
            .w_full()
            .gap_3()
            .child(self.render_spotlight_stage(target_btn, cx))
            .child(
                v_flex()
                    .w_full()
                    .gap_1p5()
                    .items_center()
                    .px_3()
                    .py_2p5()
                    .rounded(radius)
                    .bg(bg.opacity(0.35))
                    .border_1()
                    .border_color(border)
                    .child(prompt_line)
                    .child(
                        div()
                            .text_xs()
                            .text_color(fg_muted)
                            .child(t("settings.controller_map.wizard.lock_hint")),
                    ),
            )
            .children(warning_banner)
            .child(footer)
            .into_any_element()
    }

    fn render_review(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (fg_main, fg_muted, border, bg, secondary, radius) = (
            theme.foreground,
            theme.muted_foreground,
            theme.border,
            theme.background,
            theme.secondary,
            theme.radius,
        );
        let shown = self.shown_kind(cx);

        let mid = CALIBRATION_ORDER.len().div_ceil(2);
        let render_column = |range: std::ops::Range<usize>, cx: &mut Context<Self>| {
            let mut col = v_flex().flex_1().min_w_0().gap_1();
            for ix in range {
                let Some(&logical) = CALIBRATION_ORDER.get(ix) else {
                    continue;
                };
                let assigned = self.assignments.get(ix).copied().flatten();
                let target_name = calibration_button_name(logical, shown);
                let value_el = match assigned {
                    Some(physical) => render_keycap(
                        calibration_cap_label(physical, shown),
                        is_round_button(physical),
                        true,
                        cx,
                    ),
                    None => Tag::secondary()
                        .xsmall()
                        .outline()
                        .child(t("settings.controller_map.wizard.default_skipped"))
                        .into_any_element(),
                };
                col = col.child(
                    h_flex()
                        .id(ElementId::Name(format!("wizard-review-row-{ix}").into()))
                        .w_full()
                        .px_2p5()
                        .py_1p5()
                        .gap_2()
                        .items_center()
                        .justify_between()
                        .rounded(radius)
                        .bg(bg.opacity(0.45))
                        .border_1()
                        .border_color(border)
                        .hover(move |s| s.bg(secondary))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| this.jump_to_step(ix, cx)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .font_medium()
                                .text_color(fg_main)
                                .child(target_name),
                        )
                        .child(value_el),
                );
            }
            col
        };

        let left_col = render_column(0..mid, cx);
        let right_col = render_column(mid..CALIBRATION_ORDER.len(), cx);

        let footer = h_flex()
            .w_full()
            .pt_2()
            .border_t_1()
            .border_color(border)
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                Button::new("wizard-start-over")
                    .outline()
                    .small()
                    .icon(IconName::RotateCcw)
                    .label(t("settings.controller_map.wizard.start_over"))
                    .on_click(cx.listener(|this, _, _, cx| this.start_over(cx))),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("wizard-review-cancel")
                            .ghost()
                            .small()
                            .label(t("settings.controller_map.wizard.cancel"))
                            .on_click(cx.listener(|this, _, window, cx| this.cancel(window, cx))),
                    )
                    .child(
                        Button::new("wizard-save")
                            .primary()
                            .small()
                            .label(t("settings.controller_map.wizard.save"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.save_and_close(window, cx)),
                            ),
                    ),
            );

        v_flex()
            .w_full()
            .gap_3()
            .child(
                v_flex()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(fg_main)
                            .child(t("settings.controller_map.wizard.review_title")),
                    )
                    .child(div().text_xs().text_color(fg_muted).child(t_args(
                        "settings.controller_map.wizard.review_subtitle",
                        &[("controller", self.target.name.as_str())],
                    ))),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_start()
                    .child(left_col)
                    .child(right_col),
            )
            .child(footer)
            .into_any_element()
    }
}

impl Render for CalibrationWizard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (fg_main, fg_muted) = (theme.foreground, theme.muted_foreground);

        let badge_text = if self.is_review() {
            t("settings.controller_map.wizard.review_badge")
        } else {
            let current = (self.step + 1).to_string();
            let total = CALIBRATION_ORDER.len().to_string();
            t_args(
                "settings.controller_map.wizard.step_progress",
                &[("current", current.as_str()), ("total", total.as_str())],
            )
        };

        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_base()
                            .font_semibold()
                            .text_color(fg_main)
                            .child(t("settings.controller_map.wizard.title")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(fg_muted)
                            .truncate()
                            .child(self.target.name.clone()),
                    ),
            )
            .child(Tag::primary().xsmall().outline().child(badge_text));

        let body = match self.current_target() {
            Some(target_btn) => self.render_capturing(target_btn, cx),
            None => self.render_review(cx),
        };

        v_flex()
            .w_full()
            .gap_3()
            .child(header)
            .child(self.render_progress_strip(cx))
            .child(body)
    }
}
