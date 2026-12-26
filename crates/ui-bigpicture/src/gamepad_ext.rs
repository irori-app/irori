//! Shared controller label extensions and cross-satellite input-source/pointer
//! state used by Big Picture core and all Big Picture satellite crates.

use std::cell::Cell;

use gpui_kit::SharedString;
use irori_ui::gamepad::{Battery, ControllerKind, GamepadInput, InputSource};
use irori_ui::hooks::{WebViewPointerCmd, WebViewPointerSink};
use irori_ui::i18n::{t, t_args};
use parking_lot::RwLock;

/// Localized display names for [`ControllerKind`], backed by Big Picture's
/// `bigpicture.controller.*` catalogs.
pub trait ControllerKindExt {
    /// Localized short name such as `"Xbox controller"` or `"DualSense"`.
    fn label(self) -> SharedString;
}

impl ControllerKindExt for ControllerKind {
    fn label(self) -> SharedString {
        crate::register_catalogs();
        match self {
            Self::Xbox => t("bigpicture.controller.xbox"),
            Self::PlayStation4 => SharedString::new_static("DualShock 4"),
            Self::PlayStation5 => SharedString::new_static("DualSense"),
            Self::Nintendo => t("bigpicture.controller.nintendo"),
            Self::SteamController => t("bigpicture.controller.steam_controller"),
            Self::SteamDeck => t("bigpicture.controller.steam"),
            Self::Generic => t("bigpicture.controller.generic"),
        }
    }
}

/// Localized status labels for [`Battery`], backed by Big Picture's
/// `bigpicture.battery.*` catalogs.
pub trait BatteryExt {
    /// Short translated text such as `"80%"` or `"Charging 40%"`; `None` when
    /// unknown or wired.
    fn label(self) -> Option<String>;
}

impl BatteryExt for Battery {
    fn label(self) -> Option<String> {
        crate::register_catalogs();
        let text = match self {
            Battery::Discharging(level) => t_args(
                "bigpicture.battery.level",
                &[("level", level.to_string().as_str())],
            ),
            Battery::Charging(level) => t_args(
                "bigpicture.battery.charging",
                &[("level", level.to_string().as_str())],
            ),
            Battery::Full => t("bigpicture.battery.full"),
            Battery::Unknown | Battery::Wired => return None,
        };
        Some(text.to_string())
    }
}

thread_local! {
    /// Set while the gamepad router is dispatching a translated keyboard event,
    /// so keyboard-event observers ignore synthetic events it generated.
    static SYNTHESIZING: Cell<bool> = const { Cell::new(false) };
    /// Whether the most recently routed Big Picture input originated from a
    /// gamepad or the keyboard/mouse.
    static LAST_INPUT_SOURCE: Cell<InputSource> = const { Cell::new(InputSource::Keyboard) };
}

static WEBVIEW_POINTER: RwLock<Option<WebViewPointerSink>> = RwLock::new(None);

/// Whether the last input delivered to Big Picture came from a gamepad or the
/// keyboard.
pub fn last_input_source() -> InputSource {
    LAST_INPUT_SOURCE.with(Cell::get)
}

/// Record the origin of the current Big Picture input.
pub fn set_last_input_source(source: InputSource) {
    LAST_INPUT_SOURCE.with(|s| s.set(source));
}

/// Whether the gamepad router is currently dispatching a synthetic keyboard
/// event.
pub fn is_synthesizing() -> bool {
    SYNTHESIZING.with(Cell::get)
}

/// Run `f` with the synthesizing guard enabled on the current thread.
pub fn with_synthesizing<R>(f: impl FnOnce() -> R) -> R {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            SYNTHESIZING.with(|s| s.set(self.0));
        }
    }
    let prev = SYNTHESIZING.with(|s| s.replace(true));
    let _reset = Reset(prev);
    f()
}

/// Attach or clear the active in-app WebView (`irori-sign-in --store`)
/// virtual-pointer sink so controller navigation drives the Nexus download
/// window while it sits above Big Picture.
pub fn set_webview_pointer(sink: Option<WebViewPointerSink>) {
    *WEBVIEW_POINTER.write() = sink;
}

/// Forward a gamepad input to the active in-app WebView virtual pointer when
/// one is installed. Returns `true` if the input was consumed.
pub fn forward_webview_pointer(input: GamepadInput) -> bool {
    let Some(sink) = WEBVIEW_POINTER.read().clone() else {
        return false;
    };
    let cmd = match input {
        GamepadInput::Left => Some(WebViewPointerCmd::Move { dx: -36, dy: 0 }),
        GamepadInput::Right => Some(WebViewPointerCmd::Move { dx: 36, dy: 0 }),
        GamepadInput::Up => Some(WebViewPointerCmd::Move { dx: 0, dy: -36 }),
        GamepadInput::Down => Some(WebViewPointerCmd::Move { dx: 0, dy: 36 }),
        GamepadInput::Confirm => Some(WebViewPointerCmd::Click),
        GamepadInput::Alt => Some(WebViewPointerCmd::Scroll { dy: 240 }),
        GamepadInput::Search => Some(WebViewPointerCmd::Scroll { dy: -240 }),
        GamepadInput::PrevPage => Some(WebViewPointerCmd::Back),
        GamepadInput::NextPage => Some(WebViewPointerCmd::Forward),
        GamepadInput::Back => {
            *WEBVIEW_POINTER.write() = None;
            Some(WebViewPointerCmd::Close)
        }
        _ => None,
    };
    if let Some(cmd) = cmd {
        sink(cmd);
    }
    true
}
