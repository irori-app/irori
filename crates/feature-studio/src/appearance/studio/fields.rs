use super::*;
use crate::host::settings::Density;
pub(super) use irori_packs::share::studio::fields::FieldKey as Key;

pub(super) trait KeyUi {
    fn title(self) -> SharedString;
    fn shown(self, d: &Design) -> SharedString;
    fn adjust_local(self, design: &mut Design, delta: i32, reset: Option<&Design>);
}

impl KeyUi for Key {
    fn title(self) -> SharedString {
        t(self.title_key())
    }

    fn shown(self, d: &Design) -> SharedString {
        let a = &d.draft.desktop;
        if let Some(hex) = self.color(&a.seed) {
            return hex.to_owned().into();
        }
        let toggle = |yes| {
            t(if yes {
                "ui.settings_transfer.value_on"
            } else {
                "ui.settings_transfer.value_off"
            })
        };
        match self {
            Self::Font => a.font.clone(),
            Self::Size => format!("{:.0}%", a.typography * 100.),
            Self::Border => format!("{:.1} px", a.border),
            Self::Opacity => format!("{:.0}%", a.opacity * 100.),
            Self::Sidebar => {
                return t(match a.sidebar.as_str() {
                    "compact" => "settings.option.density.compact",
                    "wide" => "library.edit.slot.wide",
                    _ => "library.look.bg_blur_standard",
                });
            }
            Self::Radius => format!("{} px", a.radius),
            Self::Lift => format!("{} px", a.lift),
            Self::Density => {
                return t(match a.density {
                    Density::Compact => "settings.option.density.compact",
                    Density::Comfortable => "settings.option.density.comfortable",
                    Density::Spacious => "settings.option.density.spacious",
                });
            }
            Self::Expose(k) => return toggle(d.controls.contains_key(&k)),
            Self::Remix => return toggle(d.allow_remix),
            _ => String::new(),
        }
        .into()
    }

    fn adjust_local(self, design: &mut Design, delta: i32, reset: Option<&Design>) {
        self.adjust(design, delta, reset, &crate::palette::COLORS, || {
            self.title().to_string()
        });
    }
}
