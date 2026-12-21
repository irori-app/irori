//! Localized display names for controller families and battery states,
//! backed by Big Picture's `bigpicture.*` translation catalogs.

use gpui_kit::SharedString;
use irori_ui::gamepad::{Battery, ControllerKind};
use irori_ui::i18n::{t, t_args};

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
