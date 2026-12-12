//! Interactive GPUI key-capture control for ReShade's `[INPUT]` hotkeys
//! (`KeyOverlay`, `KeyEffects`).
//!
//! Zero background hooks or polling: attaches `.capture_key_down` only while
//! focused in listening mode, converting the keystroke and Ctrl/Shift/Alt
//! modifiers through `irori_reshade::ReshadeKey::from_gpui_key`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, ElementId, EventEmitter, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, SharedString, Styled as _, Window, div,
};
use irori_reshade::ReshadeKey;
use irori_reshade::optiscaler_keys::is_modifier_key;
use irori_ui::i18n::{t, t_args};

use crate::widgets::CAPSULE_RADIUS;

/// Emitted when the user captures a new key or resets/clears the binding.
pub(super) struct ReshadeKeyCaptured(pub(super) Option<ReshadeKey>);

/// Interactive button that listens for one keystroke (with optional
/// Ctrl/Shift/Alt modifiers) and formats it for `ReShade.ini`.
pub(super) struct ReshadeKeyCapture {
    id: SharedString,
    focus: FocusHandle,
    listening: bool,
    disabled: bool,
    value: Option<ReshadeKey>,
    /// When `Some`, resetting restores this built-in default (for example
    /// `Home` for `KeyOverlay`). When `None`, resetting clears the shortcut.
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
            if disabled {
                self.listening = false;
            }
            cx.notify();
        }
    }

    fn start_listening(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        self.listening = true;
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn cancel_listening(&mut self, cx: &mut Context<Self>) {
        if self.listening {
            self.listening = false;
            cx.notify();
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.listening {
            return;
        }
        cx.stop_propagation();
        let key = event.keystroke.key.as_str();
        if key.eq_ignore_ascii_case("escape") {
            self.cancel_listening(cx);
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

    fn reset(&mut self, cx: &mut Context<Self>) {
        self.listening = false;
        self.value = self.default_key;
        cx.emit(ReshadeKeyCaptured(None));
        cx.notify();
    }

    fn button_label(&self) -> SharedString {
        if self.listening {
            return t("settings.reshade.config.hotkey_listening");
        }
        match (self.value, self.default_key) {
            (Some(k), Some(def)) if k == def => t_args(
                "settings.reshade.config.hotkey_default",
                &[("key", &def.display_label())],
            ),
            (Some(k), _) => k.display_label().into(),
            (None, Some(def)) => t_args(
                "settings.reshade.config.hotkey_default",
                &[("key", &def.display_label())],
            ),
            (None, None) => t("settings.reshade.config.hotkey_unset"),
        }
    }

    fn can_reset(&self) -> bool {
        match (self.value, self.default_key) {
            (Some(k), Some(def)) => k != def,
            (Some(_), None) => true,
            (None, _) => false,
        }
    }
}

impl Render for ReshadeKeyCapture {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.listening && !self.focus.is_focused(window) {
            self.listening = false;
        }
        let listening = self.listening;
        let disabled = self.disabled;
        let can_reset = self.can_reset();
        let label = self.button_label();
        let reset_label = if self.default_key.is_some() {
            t("settings.reshade.config.hotkey_reset")
        } else {
            t("settings.reshade.config.hotkey_clear")
        };
        let btn_id = ElementId::Name(format!("{}-btn", self.id).into());
        let reset_id = ElementId::Name(format!("{}-reset", self.id).into());

        let mut capture_btn = Button::new(btn_id)
            .small()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::Keyboard)
            .label(label)
            .disabled(disabled)
            .on_click(cx.listener(|this, _, window, cx| {
                if this.listening {
                    this.cancel_listening(cx);
                } else {
                    this.start_listening(window, cx);
                }
            }));
        capture_btn = if listening {
            capture_btn.primary()
        } else {
            capture_btn.outline()
        };

        div()
            .id(ElementId::Name(self.id.clone()))
            .track_focus(&self.focus)
            .when(listening, |el| {
                el.capture_key_down(cx.listener(Self::on_key_down))
            })
            .child(h_flex().gap_2().items_center().child(capture_btn).when(
                can_reset && !listening,
                |row| {
                    row.child(
                        Button::new(reset_id)
                            .ghost()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .label(reset_label)
                            .disabled(disabled)
                            .on_click(cx.listener(|this, _, _, cx| this.reset(cx))),
                    )
                },
            ))
    }
}
