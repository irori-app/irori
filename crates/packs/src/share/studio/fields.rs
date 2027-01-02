//! Headless desktop appearance field definitions and adjustment math.
use irori_addon_options::Target;
use irori_settings_schema::settings::Density;

use crate::{ThemeModePref, ThemeSeed};

use super::{Design, editing::cycle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKey {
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

impl FieldKey {
    pub fn title_key(self) -> &'static str {
        use FieldKey::*;
        match self {
            Background => "settings.art.background",
            Panel => "addons.studio.panel",
            Text => "addons.studio.text",
            Accent | Expose(Target::Accent) => "bigpicture.editor.accent",
            Font => "settings.field.ui_font_family.label",
            Size | Expose(Target::Typography) => "addons.label.font_scale",
            Border | Expose(Target::Border) => "settings.addons.layout.border",
            Opacity | Expose(Target::Opacity) => "settings.addons.layout.opacity",
            Sidebar | Expose(Target::Sidebar) => "settings.pair.sidebar",
            Radius | Expose(Target::Radius) => "settings.addons.layout.radius",
            Lift | Expose(Target::Lift) => "addons.studio.lift",
            Density | Expose(Target::Density) => "settings.field.ui_density.label",
            Remix | Expose(Target::Setting | Target::Home | Target::GameAccent) => {
                "addons.studio.remix"
            }
        }
    }

    pub fn color(self, seed: &ThemeSeed) -> Option<&str> {
        match self {
            Self::Background => Some(&seed.background),
            Self::Panel => Some(&seed.surface),
            Self::Text => Some(&seed.foreground),
            Self::Accent => Some(&seed.accent),
            _ => None,
        }
    }

    pub fn set_color(self, d: &mut Design, value: String) {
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

    pub fn adjust(
        self,
        design: &mut Design,
        delta: i32,
        reset: Option<&Design>,
        palette_colors: &[&str],
        expose_label: impl FnOnce() -> String,
    ) {
        let orig = reset.map(|o| &o.draft);
        let number = |n: f32, step: f32, min: f32, max: f32| {
            ((n / step).round() + delta as f32)
                .mul_add(step, 0.)
                .clamp(min, max)
        };
        if let Some(raw) = self.color(&design.draft.desktop.seed) {
            let next = orig
                .and_then(|o| self.color(&o.desktop.seed))
                .map(str::to_owned)
                .unwrap_or_else(|| cycle(palette_colors, raw, delta).to_owned());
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
                *font = da.map(|o| o.font.clone()).unwrap_or_else(|| {
                    cycle(&["irori", "system", "serif", "mono"], font.as_str(), delta).to_owned()
                });
            }
            Self::Size => {
                a.typography =
                    da.map_or_else(|| number(a.typography, 0.05, 0.8, 1.4), |o| o.typography);
            }
            Self::Border => {
                a.border = da.map_or_else(|| number(a.border, 0.5, 0.5, 4.), |o| o.border);
            }
            Self::Opacity => {
                a.opacity = da.map_or_else(|| number(a.opacity, 0.05, 0.3, 1.), |o| o.opacity);
            }
            Self::Radius => {
                a.radius = da.map_or_else(|| number(a.radius, 1., 0., 24.), |o| o.radius);
            }
            Self::Lift => {
                let max = if design.controls.contains_key(&Target::Lift) {
                    6.
                } else {
                    12.
                };
                a.lift = da.map_or_else(|| number(a.lift, 1., 0., max), |o| o.lift);
            }
            Self::Sidebar => {
                a.sidebar = da.map(|o| o.sidebar.clone()).unwrap_or_else(|| {
                    cycle(&["compact", "standard", "wide"], a.sidebar.as_str(), delta).to_owned()
                });
            }
            Self::Density => {
                let values = [Density::Compact, Density::Comfortable, Density::Spacious];
                a.density = da.map_or_else(|| cycle(&values, a.density, delta), |o| o.density);
            }
            Self::Remix => {
                design.allow_remix = reset.map_or(!design.allow_remix, |o| o.allow_remix);
            }
            Self::Expose(k) => {
                if let Some(o) = reset {
                    design.controls.remove(&k);
                    if let Some(label) = o.controls.get(&k) {
                        design.controls.insert(k, label.clone());
                    }
                } else if design.controls.remove(&k).is_none() {
                    let label: String = expose_label()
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
