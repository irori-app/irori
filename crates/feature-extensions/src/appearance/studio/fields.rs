use super::*;
use irori_core::settings::Density;
use irori_packs::BpAutoAccent;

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
    Layout,
    Shape,
    Expand,
    Focus,
    Auto,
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
            Layout => "bigpicture.editor.layout",
            Shape => "bigpicture.editor.cover_shape",
            Expand => "bigpicture.editor.expand_cover",
            Focus => "settings.option.library_layout.focus",
            Auto => "bigpicture.editor.accent_auto",
            Remix => "addons.studio.remix",
            Expose(target) => {
                return match target {
                    Target::Home => Layout,
                    Target::Lift => Lift,
                    Target::Density => Density,
                    Target::Radius => Radius,
                    Target::GameAccent => Auto,
                    Target::Accent => Accent,
                    Target::Setting => Remix,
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

    pub(super) fn set_color(self, d: &mut Design, tv: bool, value: String) {
        let seed = if tv {
            &mut d.draft.screen.seed
        } else {
            &mut d.draft.desktop.seed
        };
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

    pub(super) fn shown(self, d: &Design, tv: bool) -> SharedString {
        let a = &d.draft.desktop;
        let b = &d.draft.screen;
        if let Some(hex) = self.color(if tv { &b.seed } else { &a.seed }) {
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
            Self::Font => {
                if tv {
                    b.font.clone()
                } else {
                    a.font.clone()
                }
            }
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
            Self::Layout => return t(&format!("bigpicture.layout.{}", b.layout)),
            Self::Shape => {
                return t(&format!(
                    "bigpicture.cover_shape.{}",
                    b.covers.shape.as_deref().unwrap_or("portrait")
                ));
            }
            Self::Expand => return toggle(b.covers.expand_focused_cover.unwrap_or(false)),
            Self::Focus => format!("{:.0}%", b.focus.scale.unwrap_or(1.18) * 100.),
            Self::Auto => return toggle(b.auto_accent != BpAutoAccent::Off),
            Self::Expose(k) => return toggle(d.controls.contains_key(&k)),
            Self::Remix => return toggle(d.allow_remix),
            _ => String::new(),
        }
        .into()
    }

    pub(super) fn adjust(self, design: &mut Design, tv: bool, delta: i32, reset: Option<&Design>) {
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
        let seed = |d: &Draft| {
            if tv {
                d.screen.seed.clone()
            } else {
                d.desktop.seed.clone()
            }
        };
        if let Some(raw) = self.color(&seed(&design.draft)) {
            let next = orig
                .and_then(|o| self.color(&seed(o)).map(str::to_owned))
                .unwrap_or_else(|| cycle(raw, &crate::author_options::wheel::COLORS));
            self.set_color(design, tv, next);
            if self == Self::Background
                && let Some(o) = orig
            {
                if tv {
                    design.draft.screen.seed.mode = o.screen.seed.mode;
                } else {
                    design.draft.desktop.seed.mode = o.desktop.seed.mode;
                }
            }
            return;
        }
        let a = &mut design.draft.desktop;
        let b = &mut design.draft.screen;
        let da = orig.map(|o| &o.desktop);
        let db = orig.map(|o| &o.screen);
        match self {
            Self::Font => {
                let font = if tv { &mut b.font } else { &mut a.font };
                *font = orig
                    .map(|o| {
                        if tv {
                            o.screen.font.clone()
                        } else {
                            o.desktop.font.clone()
                        }
                    })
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
            Self::Layout => {
                b.layout = db
                    .map(|o| o.layout.clone())
                    .unwrap_or_else(|| cycle(&b.layout, &irori_packs::home::PRESETS))
            }
            Self::Shape => {
                b.covers.shape = db.map_or_else(
                    || {
                        Some(cycle(
                            b.covers.shape.as_deref().unwrap_or("portrait"),
                            &["portrait", "square", "landscape", "auto"],
                        ))
                    },
                    |o| o.covers.shape.clone(),
                )
            }
            Self::Expand => {
                b.covers.expand_focused_cover = db.map_or_else(
                    || Some(!b.covers.expand_focused_cover.unwrap_or(false)),
                    |o| o.covers.expand_focused_cover,
                )
            }
            Self::Focus => {
                b.focus.scale = db.map_or_else(
                    || Some(number(b.focus.scale.unwrap_or(1.18), 0.01, 1., 1.35)),
                    |o| o.focus.scale,
                )
            }
            Self::Auto => {
                b.auto_accent = db.map_or_else(
                    || {
                        if b.auto_accent == BpAutoAccent::Off {
                            BpAutoAccent::AccentOnly
                        } else {
                            BpAutoAccent::Off
                        }
                    },
                    |o| o.auto_accent,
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
