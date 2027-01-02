//! Keep drafts local until the user accepts a valid value.
use super::SettingsForm;
use crate::widgets::capsule_input_shell;
use gpui_kit::component::button::Button;
use gpui_kit::component::dialog::DialogButtonProps;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    AppContext as _, Context, Focusable as _, ParentElement as _, SharedString, Styled as _,
    Window, div,
};
use irori_ui::{
    components::clamped_modal_width,
    i18n::{t, t_args},
    theme::UiColors,
};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy)]
pub(super) enum Editor {
    Game,
    Output,
    Refresh,
    Idle,
    Cap(Option<u32>),
    Args,
}

impl Editor {
    pub(super) fn title(self) -> SharedString {
        match self {
            Self::Game => t("settings.pair.game_resolution"),
            Self::Output => t("settings.pair.output_resolution"),
            Self::Refresh => t("settings.field.gamescope_refresh_rate.label"),
            Self::Idle => t("settings.field.gamescope_fps_limiter_no_focus.label"),
            Self::Args => t("settings.field.gamescope_additional_options.label"),
            Self::Cap(_) => t("settings.gamescope.active_fps_label"),
        }
    }
    pub(super) fn paths(self) -> (&'static str, Option<&'static str>) {
        match self {
            Self::Game => ("gamescope.gameWidth", Some("gamescope.gameHeight")),
            Self::Output => ("gamescope.upscaleWidth", Some("gamescope.upscaleHeight")),
            Self::Refresh => ("gamescope.iroriRefreshRate", None),
            Self::Idle => ("gamescope.fpsLimiterNoFocus", None),
            Self::Args => ("gamescope.additionalOptions", None),
            Self::Cap(_) => ("DXVKFpsCap", None),
        }
    }
    pub(super) fn valid(self, text: &str) -> bool {
        match self {
            Self::Args => true,
            _ if !text.bytes().all(|b| b.is_ascii_digit()) => false,
            Self::Refresh => {
                text.is_empty() || text == "0" || matches!(text.parse::<u32>(), Ok(24..=500))
            }
            Self::Idle => text.is_empty() || matches!(text.parse::<u32>(), Ok(0..=999)),
            Self::Cap(_) => matches!(text.parse::<u32>(), Ok(0..=999)),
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
        if let Self::Cap(_) = self {
            form.apply_fps_cap(irori_runtime::frame_limit::parse_fps(a), w, cx);
            return;
        }
        let (path, second) = self.paths();
        if second.is_some() {
            form.save_resolution(matches!(self, Self::Output), a, b, w, cx);
            return;
        }
        let first = if matches!(self, Self::Idle | Self::Refresh) && a.parse::<u32>() == Ok(0) {
            ""
        } else {
            a
        };
        form.write_gamescope(path, first.into(), w, cx);
    }
    pub(super) fn open(self, form: &SettingsForm, w: &mut Window, cx: &mut Context<SettingsForm>) {
        let (a, b) = self.paths();
        let value = match self {
            Self::Cap(current) => current.unwrap_or_default().to_string(),
            _ => form.string_value(a),
        };
        let first = cx.new(|cx| InputState::new(w, cx).default_value(value));
        let limiter = form.string_value("iroriFpsLimiter");
        let selected = Rc::new(Cell::new(None));
        let gamescope = form.fps_gamescope_on();
        let native = form.native || form.bool_value("iroriNoWine");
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
            if matches!(self, Self::Cap(_) | Self::Idle | Self::Refresh) {
                body = body.child(div().text_sm().child(t("settings.gamescope.zero_off")));
            }
            if matches!(self, Self::Cap(_)) {
                body = body.child(limiter_button(
                    selected.clone(),
                    &limiter,
                    gamescope,
                    native,
                ));
            }
            let selected = selected.clone();
            if invalid.get() {
                body = body.child(
                    div()
                        .text_sm()
                        .text_color(UiColors::of(cx).danger_fg)
                        .child(if matches!(self, Self::Refresh) {
                            t_args(
                                "settings.validate.number_range",
                                &[("min", "24"), ("max", "500")],
                            )
                        } else if matches!(self, Self::Idle | Self::Cap(_)) {
                            t_args(
                                "settings.validate.number_range",
                                &[("min", "0"), ("max", "999")],
                            )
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
                            if let Some(method) = selected.get() {
                                form.write("iroriFpsLimiter", method.into(), w, cx);
                            }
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

fn limiter_button(
    selected: Rc<Cell<Option<&'static str>>>,
    current: &str,
    gamescope: bool,
    native: bool,
) -> impl gpui_kit::IntoElement + use<> {
    let choices = [
        ("auto", t("settings.option.fps_limiter.auto"), false),
        ("gamescope", "Gamescope".into(), !gamescope),
        ("mangohud", "MangoHud".into(), gamescope),
        ("dxvk", "DXVK".into(), native),
    ];
    let active = if let Some(chosen) = selected.get() {
        chosen
    } else {
        current
    };
    let (key, name) = choices
        .iter()
        .find(|(key, _, _)| *key == active)
        .map(|(key, name, _)| (*key, name.clone()))
        .unwrap_or(("auto", t("settings.option.fps_limiter.auto")));
    Button::new("gs-limit-method")
        .outline()
        .label(format!(
            "{} · {name}",
            t("settings.frame_rate.limiter_short")
        ))
        .dropdown_caret(true)
        .dropdown_menu(move |mut menu, _, _| {
            for (method, label, disabled) in choices.clone() {
                let selected = selected.clone();
                menu = menu.item(
                    PopupMenuItem::new(label)
                        .checked(method == key)
                        .disabled(disabled)
                        .on_click(move |_, window, _| {
                            selected.set(Some(method));
                            window.refresh();
                        }),
                );
            }
            menu
        })
}
