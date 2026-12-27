//! Interactive GPUI key-capture control for ReShade's `[INPUT]` hotkeys.

use gpui_kit::assets::IconName;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, EventEmitter, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, SharedString, Styled as _, Window, div,
};
use irori_reshade::ReshadeKey;
use irori_reshade::optiscaler_keys::is_modifier_key;
use irori_ui::components::CapsuleBtnVariant;
use irori_ui::i18n::{t, t_args};

use crate::graphics_mods::{CapsuleBtnExt as _, dyn_btn, dyn_id};

pub(super) struct ReshadeKeyCaptured(pub(super) Option<ReshadeKey>);

pub(super) struct ReshadeKeyCapture {
    id: SharedString,
    focus: FocusHandle,
    listening: bool,
    disabled: bool,
    value: Option<ReshadeKey>,
    default_key: Option<ReshadeKey>,
}

impl EventEmitter<ReshadeKeyCaptured> for ReshadeKeyCapture {}

impl Focusable for ReshadeKeyCapture {
    fn focus_handle(&self, _: &gpui_kit::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ReshadeKeyCapture {
    pub(super) fn new(
        id: impl Into<SharedString>,
        value: Option<ReshadeKey>,
        default_key: Option<ReshadeKey>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            id: id.into(),
            focus: cx.focus_handle(),
            listening: false,
            disabled: false,
            value,
            default_key,
        }
    }

    pub(super) fn set_value(&mut self, value: Option<ReshadeKey>, cx: &mut Context<Self>) {
        if self.value != value {
            self.value = value;
            cx.notify();
        }
    }

    pub(super) fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        if self.disabled != disabled {
            self.disabled = disabled;
            self.listening &= !disabled;
            cx.notify();
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.listening {
            return;
        }
        cx.stop_propagation();
        let key = event.keystroke.key.as_str();
        if key.eq_ignore_ascii_case("escape") {
            self.listening = false;
            cx.notify();
            return;
        }
        if is_modifier_key(key) {
            return;
        }
        let m = event.keystroke.modifiers;
        if let Some(captured) = ReshadeKey::from_gpui_key(key, m.control, m.shift, m.alt) {
            self.value = Some(captured);
            self.listening = false;
            cx.emit(ReshadeKeyCaptured(Some(captured)));
            cx.notify();
        }
    }

    fn button_label(&self) -> SharedString {
        if self.listening {
            return t("settings.reshade.config.hotkey_listening");
        }
        match (self.value, self.default_key) {
            (None, Some(def)) => t_args(
                "settings.reshade.config.hotkey_default",
                &[("key", &def.display_label())],
            ),
            (Some(k), Some(def)) if k == def => t_args(
                "settings.reshade.config.hotkey_default",
                &[("key", &def.display_label())],
            ),
            (Some(k), _) => k.display_label().into(),
            (None, None) => t("settings.reshade.config.hotkey_unset"),
        }
    }

    fn can_reset(&self) -> bool {
        self.value.is_some() && self.value != self.default_key
    }
}

impl Render for ReshadeKeyCapture {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.listening && !self.focus.is_focused(window) {
            self.listening = false;
        }
        let (listening, disabled, can_reset) = (self.listening, self.disabled, self.can_reset());
        let variant = if listening {
            CapsuleBtnVariant::Primary
        } else {
            CapsuleBtnVariant::Outline
        };
        let capture_btn = dyn_btn(format!("{}-btn", self.id), variant, self.button_label())
            .with_icon(IconName::Keyboard)
            .with_disabled(disabled)
            .on_click_fn(cx.listener(|this, _, w, cx| {
                if this.listening {
                    this.listening = false;
                } else if !this.disabled {
                    this.listening = true;
                    this.focus.focus(w, cx);
                }
                cx.notify();
            }));
        let reset_label = if self.default_key.is_some() {
            t("settings.reshade.config.hotkey_reset")
        } else {
            t("settings.reshade.config.hotkey_clear")
        };

        div()
            .id(dyn_id(self.id.clone()))
            .track_focus(&self.focus)
            .when(listening, |el| {
                el.capture_key_down(cx.listener(Self::on_key_down))
            })
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(capture_btn)
                    .when(!listening, |row| {
                        row.child(
                            dyn_btn(
                                format!("{}-reset", self.id),
                                CapsuleBtnVariant::Ghost,
                                reset_label,
                            )
                            .with_disabled(disabled)
                            .on_click_fn(cx.listener(
                                move |this, _, w, cx| {
                                    if can_reset {
                                        this.listening = false;
                                        this.value = this.default_key;
                                        cx.emit(ReshadeKeyCaptured(None));
                                        cx.notify();
                                    }
                                    crate::graphics_mods::reset_feedback(
                                        can_reset,
                                        this.button_label(),
                                        w,
                                        cx,
                                    );
                                },
                            )),
                        )
                    }),
            )
    }
}
