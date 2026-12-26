//! Keep drafts local until the user accepts a valid value.
use super::SettingsForm;
use crate::widgets::capsule_input_shell;
use gpui_kit::component::dialog::DialogButtonProps;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    AppContext as _, Context, Focusable as _, ParentElement as _, SharedString, Styled as _,
    Window, div,
};
use irori_ui::{components::clamped_modal_width, i18n::t, theme::UiColors};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy)]
pub(super) enum Editor {
    Game,
    Output,
    Idle,
    Args,
}

impl Editor {
    pub(super) fn title(self) -> SharedString {
        match self {
            Self::Game => t("settings.pair.game_resolution"),
            Self::Output => t("settings.pair.output_resolution"),
            Self::Idle => t("settings.field.gamescope_fps_limiter_no_focus.label"),
            Self::Args => t("settings.field.gamescope_additional_options.label"),
        }
    }
    pub(super) fn paths(self) -> (&'static str, Option<&'static str>) {
        match self {
            Self::Game => ("gamescope.gameWidth", Some("gamescope.gameHeight")),
            Self::Output => ("gamescope.upscaleWidth", Some("gamescope.upscaleHeight")),
            Self::Idle => ("gamescope.fpsLimiterNoFocus", None),
            Self::Args => ("gamescope.additionalOptions", None),
        }
    }
    pub(super) fn valid(self, text: &str) -> bool {
        match self {
            Self::Args => true,
            Self::Idle => text.is_empty() || matches!(text.parse::<u32>(), Ok(0..=999)),
            _ => matches!(text.parse::<u32>(), Ok(1..=16384)),
        }
    }

    pub(super) fn save(
        self,
        form: &mut SettingsForm,
        a: &str,
        b: &str,
        w: &mut Window,
        cx: &mut Context<SettingsForm>,
    ) {
        let (path, second) = self.paths();
        let first = if matches!(self, Self::Idle) && a.parse::<u32>() == Ok(0) {
            ""
        } else {
            a
        };
        form.write_gamescope(path, first.into(), w, cx);
        if let Some(path) = second {
            form.write(path, b.into(), w, cx);
        }
    }
    pub(super) fn open(self, form: &SettingsForm, w: &mut Window, cx: &mut Context<SettingsForm>) {
        let (a, b) = self.paths();
        let first = cx.new(|cx| InputState::new(w, cx).default_value(form.string_value(a)));
        let second = b
            .map(|path| cx.new(|cx| InputState::new(w, cx).default_value(form.string_value(path))));
        let owner = cx.entity().downgrade();
        let focus = Cell::new(true);
        let invalid = Rc::new(Cell::new(false));
        w.open_alert_dialog(cx, move |dialog, w, cx| {
            if focus.replace(false) {
                first.focus_handle(cx).focus(w, cx);
            }
            let labels = match self {
                Self::Game => (
                    t("settings.field.gamescope_game_width.label"),
                    t("settings.field.gamescope_game_height.label"),
                ),
                Self::Output => (
                    t("settings.field.gamescope_upscale_width.label"),
                    t("settings.field.gamescope_upscale_height.label"),
                ),
                _ => (self.title(), SharedString::default()),
            };
            let mut inputs = h_flex().w_full().items_center().gap_2().child(
                capsule_input_shell(cx)
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&first).appearance(false).aria_label(labels.0)),
            );
            if let Some(second) = &second {
                inputs = inputs.child("×").child(
                    capsule_input_shell(cx)
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(second).appearance(false).aria_label(labels.1)),
                );
            }
            let mut body = v_flex().gap_2().child(inputs);
            if invalid.get() {
                body = body.child(
                    div()
                        .text_sm()
                        .text_color(UiColors::of(cx).danger_fg)
                        .child(if matches!(self, Self::Idle) {
                            t("settings.frame_rate.invalid")
                        } else {
                            t("settings.gamescope.invalid_size")
                        }),
                );
            }
            let (owner, first, second, invalid) = (
                owner.clone(),
                first.clone(),
                second.clone(),
                invalid.clone(),
            );
            dialog
                .title(self.title())
                .width(clamped_modal_width(26., w))
                .child(body)
                .button_props(
                    DialogButtonProps::default()
                        .show_cancel(true)
                        .cancel_text(t("settings.common.cancel"))
                        .ok_text(t("settings.common.save")),
                )
                .on_ok(move |_, w, cx| {
                    let a = first.read(cx).value();
                    let b = second.as_ref().map(|s| s.read(cx).value());
                    if !self.valid(a.trim()) || b.as_ref().is_some_and(|s| !self.valid(s.trim())) {
                        invalid.set(true);
                        w.refresh();
                        return false;
                    }
                    if let Some(owner) = owner.upgrade() {
                        owner.update(cx, |form, cx| {
                            self.save(
                                form,
                                a.trim(),
                                b.as_deref().unwrap_or_default().trim(),
                                w,
                                cx,
                            )
                        });
                    }
                    true
                })
        });
    }
}
