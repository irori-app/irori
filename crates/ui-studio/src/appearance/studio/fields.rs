use super::*;
use irori_core::settings::Density;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Key {
    Background,
    Panel,
    Text,
    Accent,
    Font,
    Size,
    Border,
    Opacity,
    Sidebar,
    Radius,
    Lift,
    Density,
    Expose(Target),
    Remix,
}

impl Key {
    pub(super) fn title(self) -> SharedString {
        use Key::*;
        t(match self {
            Background => "settings.art.background",
            Panel => "addons.studio.panel",
            Text => "addons.studio.text",
            Accent => "bigpicture.editor.accent",
            Font => "settings.field.ui_font_family.label",
            Size => "settings.hud.font_scale.label",
            Border => "settings.addons.layout.border",
            Opacity => "settings.addons.layout.opacity",
            Sidebar => "settings.pair.sidebar",
            Radius => "settings.addons.layout.radius",
            Lift => "addons.studio.lift",
            Density => "settings.field.ui_density.label",
            Remix => "addons.studio.remix",
            Expose(target) => {
                return match target {
                    Target::Lift => Lift,
                    Target::Sidebar => Sidebar,
                    Target::Typography => Size,
                    Target::Opacity => Opacity,
                    Target::Border => Border,
                    Target::Density => Density,
                    Target::Radius => Radius,
                    Target::Accent => Accent,
                    Target::Setting | Target::Home | Target::GameAccent => Remix,
                }
                .title();
            }
        })
    }

    pub(super) fn color(self, seed: &ThemeSeed) -> Option<&str> {
        match self {
            Self::Background => Some(&seed.background),
            Self::Panel => Some(&seed.surface),
            Self::Text => Some(&seed.foreground),
            Self::Accent => Some(&seed.accent),
            _ => None,
        }
    }

    pub(super) fn set_color(self, d: &mut Design, value: String) {
        let seed = &mut d.draft.desktop.seed;
        match self {
            Self::Background => {
                seed.background = value;
                seed.mode = ThemeModePref::Auto;
                seed.mode = if seed.resolved_is_dark().unwrap_or(true) {
                    ThemeModePref::Dark
                } else {
                    ThemeModePref::Light
                };
            }
            Self::Panel => seed.surface = value,
            Self::Text => seed.foreground = value,
            Self::Accent => seed.accent = value,
            _ => (),
        }
    }

    pub(super) fn shown(self, d: &Design) -> SharedString {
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

    pub(super) fn adjust(self, design: &mut Design, delta: i32, reset: Option<&Design>) {
        let orig = reset.map(|o| &o.draft);
        let cycle = |s: &str, values: &[&str]| {
            let pos = values.iter().position(|x| *x == s).unwrap_or(0);
            values
                .get((pos as i32 + delta).rem_euclid(values.len() as i32) as usize)
                .copied()
                .unwrap_or_default()
                .to_owned()
        };
        let number = |n: f32, step: f32, min: f32, max: f32| {
            ((n / step).round() + delta as f32)
                .mul_add(step, 0.)
                .clamp(min, max)
        };
        let seed = |d: &Draft| d.desktop.seed.clone();
        if let Some(raw) = self.color(&seed(&design.draft)) {
            let next = orig
                .and_then(|o| self.color(&seed(o)).map(str::to_owned))
                .unwrap_or_else(|| cycle(raw, &crate::palette::COLORS));
            self.set_color(design, next);
            if self == Self::Background
                && let Some(o) = orig
            {
                design.draft.desktop.seed.mode = o.desktop.seed.mode;
            }
            return;
        }
        let a = &mut design.draft.desktop;
        let da = orig.map(|o| &o.desktop);
        match self {
            Self::Font => {
                let font = &mut a.font;
                *font = da
                    .map(|o| o.font.clone())
                    .unwrap_or_else(|| cycle(font, &["irori", "system", "serif", "mono"]));
            }
            Self::Size => {
                a.typography =
                    da.map_or_else(|| number(a.typography, 0.05, 0.8, 1.4), |o| o.typography)
            }
            Self::Border => {
                a.border = da.map_or_else(|| number(a.border, 0.5, 0.5, 4.), |o| o.border)
            }
            Self::Opacity => {
                a.opacity = da.map_or_else(|| number(a.opacity, 0.05, 0.3, 1.), |o| o.opacity)
            }
            Self::Radius => {
                a.radius = da.map_or_else(|| number(a.radius, 1., 0., 24.), |o| o.radius)
            }
            Self::Lift => {
                a.lift = da.map_or_else(
                    || {
                        number(
                            a.lift,
                            1.,
                            0.,
                            if design.controls.contains_key(&Target::Lift) {
                                6.
                            } else {
                                12.
                            },
                        )
                    },
                    |o| o.lift,
                )
            }
            Self::Sidebar => {
                a.sidebar = da
                    .map(|o| o.sidebar.clone())
                    .unwrap_or_else(|| cycle(&a.sidebar, &["compact", "standard", "wide"]))
            }
            Self::Density => {
                a.density = da.map_or_else(
                    || {
                        let values = [Density::Compact, Density::Comfortable, Density::Spacious];
                        let pos = values
                            .iter()
                            .position(|x| *x == a.density)
                            .unwrap_or_default() as i32;
                        values
                            .get((pos + delta).rem_euclid(3) as usize)
                            .copied()
                            .unwrap_or_default()
                    },
                    |o| o.density,
                )
            }
            Self::Remix => {
                design.allow_remix = reset.map_or(!design.allow_remix, |o| o.allow_remix)
            }
            Self::Expose(k) => {
                if let Some(o) = reset {
                    design.controls.remove(&k);
                    if let Some(label) = o.controls.get(&k) {
                        design.controls.insert(k, label.clone());
                    }
                } else if design.controls.remove(&k).is_none() {
                    let label: String = self
                        .title()
                        .chars()
                        .filter(|c| c.is_alphanumeric() || " -".contains(*c))
                        .collect();
                    design.controls.insert(k, label);
                }
            }
            _ => (),
        }
    }
}
