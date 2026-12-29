//! Big Picture resolved theme colors with WCAG contrast enforcement.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, Hsla, Pixels, Rgba, px};
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, contrast, legible_towards};

use crate::theme::{Corners, Palette, Theme};

/// Theme colours Big Picture paints with, read once per frame: the
/// interface theme's, with the Big Picture theme's laid over them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Colors {
    /// Resolved once on the active look. Propagates through panel and row builders.
    pub hearth: bool,
    pub background: Hsla,
    pub foreground: Hsla,
    pub muted: Hsla,
    pub muted_foreground: Hsla,
    pub ring: Hsla,
    pub border: Hsla,
    pub popover: Hsla,
    pub primary: Hsla,
    pub primary_foreground: Hsla,
    pub danger: Hsla,
    pub red: Hsla,
    pub green: Hsla,
    pub blue: Hsla,
    pub info: Hsla,
    pub yellow: Hsla,
    pub magenta: Hsla,
    pub radius: Pixels,
    pub radius_lg: Pixels,
}

/// `a` mixed `t` of the way to `b`, opaque.
fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let (a, b) = (a.to_rgb(), b.to_rgb());
    Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: 1.0,
    }
    .into()
}

/// White on dark colours, black on light ones: where text must move to
/// read on `bg`.
fn away_from(bg: Hsla) -> Hsla {
    if contrast(gpui_kit::white(), bg) >= contrast(gpui_kit::black(), bg) {
        gpui_kit::white()
    } else {
        gpui_kit::black()
    }
}

/// Share only the resolved built-in palette with the separate in-game window.
/// No artwork, game handles, look reconstruction or disk reads on drawer frames.
struct DrawerPalette(Option<Colors>);
impl gpui_kit::Global for DrawerPalette {}

impl Colors {
    pub fn publish_for_drawer(self, cx: &mut App) -> Self {
        let next = self.hearth.then_some(self);
        if cx.try_global::<DrawerPalette>().and_then(|p| p.0) != next {
            cx.set_global(DrawerPalette(next));
        }
        self
    }

    pub fn for_drawer(cx: &App) -> Self {
        if let Some(c) = cx.try_global::<DrawerPalette>().and_then(|p| p.0)
            && let Some(nav) = cx.try_global::<irori_ui::nav::NavigatorHandle>()
            && matches!(nav.0.read(cx).current(), irori_ui::Route::BigPicture)
        {
            return c;
        }
        Self::base(cx).console_panel(cx)
    }

    /// The same narrow binding marks the selected spine, edition and inspector.
    /// This uses the existing border so there is no extra input or animation layer.
    pub fn binding<T: gpui_kit::Styled>(self, row: T) -> T {
        if self.hearth {
            row.border_l_2().border_color(self.ring).pl_2()
        } else {
            row
        }
    }

    /// The interface theme's colours.
    pub fn base(cx: &App) -> Self {
        let t = cx.theme();
        Self {
            hearth: false,
            background: t.background,
            foreground: t.foreground,
            muted: t.muted,
            muted_foreground: t.muted_foreground,
            ring: t.ring,
            border: t.border,
            popover: t.popover,
            primary: t.primary,
            primary_foreground: t.primary_foreground,
            danger: t.danger,
            red: t.red,
            green: t.green,
            blue: t.blue,
            info: t.info,
            yellow: t.yellow,
            magenta: t.magenta,
            radius: t.radius,
            radius_lg: t.radius_lg,
        }
    }

    /// Warm focus and a separate live-state accent for stock Night panels.
    /// A custom or artwork-derived palette always takes precedence.
    pub fn console_panel(mut self, cx: &App) -> Self {
        let active = cx.theme();
        if self.hearth
            || active.theme_name().as_ref() != irori_ui::theme::DEFAULT_DARK
            || self.primary != active.primary
            || self.background != active.background
            || self.popover != active.popover
        {
            return self;
        }
        self.popover = mix(self.popover, self.blue, 0.035);
        self.green = mix(self.green, self.blue, 0.38);
        self.green = mix(self.green, self.foreground, 0.25);
        self.muted_foreground = mix(self.muted_foreground, self.foreground, 0.26);
        self.with_auto_accent(mix(self.yellow, self.foreground, 0.15))
    }

    /// Override primary/ring accents from a tinted artwork color,
    /// contrast-clamped against `background` for both dark and light themes.
    pub fn with_auto_accent(mut self, tint: Hsla) -> Self {
        let toward = away_from(self.background);
        let accent = legible_towards(tint, &[self.background], ICON_CONTRAST, toward);
        self.primary = accent;
        self.ring = accent;
        self.primary_foreground = legible_towards(
            away_from(self.primary),
            &[self.primary],
            TEXT_CONTRAST,
            away_from(self.primary),
        );
        self
    }

    /// The interface theme's colours under `theme`.
    pub fn of(cx: &App, theme: &Theme) -> Self {
        Self::base(cx).themed(&theme.palette, theme.covers.corners)
    }

    /// These colours with `palette` laid over them and corners of `corners`.
    /// Text, rings and buttons are held to WCAG contrast on the surfaces
    /// they sit on, so a theme can't make Big Picture unreadable.
    pub fn themed(mut self, palette: &Palette, corners: Corners) -> Self {
        match corners {
            Corners::Sharp => {
                self.radius = px(0.);
                self.radius_lg = px(0.);
            }
            Corners::Rounded => {}
            Corners::Round => {
                self.radius = px(10.);
                self.radius_lg = px(20.);
            }
        }
        if *palette == Palette::default() {
            return self;
        }
        if let Some(bg) = palette.background {
            self.background = bg.hsla();
            let toward = away_from(self.background);
            self.muted = mix(self.background, toward, 0.1);
            self.popover = mix(self.background, toward, 0.06);
            self.border = mix(self.background, toward, 0.2);
        }
        if let Some(surface) = palette.surface {
            self.popover = surface.hsla();
            self.muted = mix(self.popover, away_from(self.popover), 0.06);
        }
        if let Some(fg) = palette.foreground {
            self.foreground = fg.hsla();
        }
        if let Some(accent) = palette.accent {
            self.primary = accent.hsla();
            self.ring = accent.hsla();
        }
        let bg = self.background;
        let surfaces = [self.background, self.popover, self.muted];
        let toward = away_from(bg);
        self.foreground = legible_towards(self.foreground, &surfaces, TEXT_CONTRAST, toward);
        self.muted_foreground = legible_towards(
            mix(self.foreground, bg, 0.35),
            &surfaces,
            TEXT_CONTRAST,
            toward,
        );
        self.ring = legible_towards(self.ring, &[bg], ICON_CONTRAST, toward);
        self.primary_foreground = legible_towards(
            self.primary_foreground,
            &[self.primary],
            TEXT_CONTRAST,
            away_from(self.primary),
        );
        for color in [
            &mut self.danger,
            &mut self.red,
            &mut self.green,
            &mut self.blue,
            &mut self.info,
            &mut self.yellow,
            &mut self.magenta,
        ] {
            *color = legible_towards(*color, &[bg], ICON_CONTRAST, toward);
        }
        self
    }
}

/// Semantic accent colour for a [`irori_services::PlayStatus`] in Big Picture.
pub fn status_color(status: Option<irori_services::PlayStatus>, c: Colors) -> Hsla {
    match status {
        Some(irori_services::PlayStatus::Playing) => c.green,
        Some(irori_services::PlayStatus::Beaten) => c.primary,
        Some(irori_services::PlayStatus::PlanToPlay) => c.blue,
        Some(irori_services::PlayStatus::OnHold) => c.yellow,
        Some(irori_services::PlayStatus::Abandoned) => c.danger,
        Some(irori_services::PlayStatus::NotPlayed) | None => c.muted_foreground,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Rgb;

    fn dark() -> Colors {
        let gray = |l: f32| Hsla {
            h: 0.0,
            s: 0.0,
            l,
            a: 1.0,
        };
        Colors {
            hearth: false,
            background: gray(0.08),
            foreground: gray(0.95),
            muted: gray(0.15),
            muted_foreground: gray(0.7),
            ring: gray(0.8),
            border: gray(0.2),
            popover: gray(0.12),
            primary: gray(0.9),
            primary_foreground: gray(0.1),
            danger: gray(0.6),
            red: gray(0.6),
            green: gray(0.6),
            blue: gray(0.6),
            info: gray(0.6),
            yellow: gray(0.6),
            magenta: gray(0.6),
            radius: px(6.),
            radius_lg: px(10.),
        }
    }

    #[test]
    fn no_palette_keeps_the_interface_colours() {
        assert_eq!(dark().themed(&Palette::default(), Corners::Rounded), dark());
        let sharp = dark().themed(&Palette::default(), Corners::Sharp);
        assert_eq!(sharp.radius_lg, px(0.));
    }

    #[test]
    fn hearth_ink_and_focus_remain_legible_on_the_actual_gallery_surfaces() {
        let theme = &crate::theme::gallery::get("hearth").unwrap().theme;
        let c = dark().themed(&theme.palette, theme.covers.corners);
        for surface in [c.background, c.popover, c.muted] {
            assert!(contrast(c.foreground, surface) >= TEXT_CONTRAST - 0.01);
            assert!(contrast(c.muted_foreground, surface) >= TEXT_CONTRAST - 0.01);
            assert!(contrast(c.ring, surface) >= ICON_CONTRAST - 0.01);
        }
        assert!(contrast(c.primary_foreground, c.primary) >= TEXT_CONTRAST - 0.01);
    }

    #[test]
    fn themed_text_stays_legible_whatever_the_palette() {
        let palettes = [
            // Dark text on a dark background.
            Palette {
                background: Some(Rgb([10, 10, 20])),
                foreground: Some(Rgb([40, 40, 50])),
                accent: Some(Rgb([20, 20, 60])),
                surface: None,
            },
            // A light theme over a dark interface theme.
            Palette {
                background: Some(Rgb([243, 237, 226])),
                foreground: None,
                accent: Some(Rgb([255, 230, 0])),
                surface: Some(Rgb([251, 248, 242])),
            },
            Palette {
                accent: Some(Rgb([255, 255, 255])),
                ..Default::default()
            },
        ];
        for palette in palettes {
            let c = dark().themed(&palette, Corners::Rounded);
            for surface in [c.background, c.popover, c.muted] {
                assert!(contrast(c.foreground, surface) >= TEXT_CONTRAST - 0.01);
                assert!(contrast(c.muted_foreground, surface) >= TEXT_CONTRAST - 0.01);
            }
            assert!(contrast(c.ring, c.background) >= ICON_CONTRAST - 0.01);
            assert!(contrast(c.primary_foreground, c.primary) >= TEXT_CONTRAST - 0.01);
            assert!(contrast(c.green, c.background) >= ICON_CONTRAST - 0.01);
        }
    }

    #[test]
    fn auto_accent_clamps_contrast_on_dark_and_light_surfaces() {
        let light_base = dark().themed(
            &Palette {
                background: Some(Rgb([246, 244, 240])),
                foreground: Some(Rgb([24, 24, 28])),
                accent: None,
                surface: Some(Rgb([255, 255, 255])),
            },
            Corners::Rounded,
        );
        for base in [dark(), light_base] {
            for rgb in [[0, 0, 0], [255, 255, 255], [255, 240, 20], [35, 110, 240]] {
                let c = base.with_auto_accent(Rgb(rgb).hsla());
                assert!(contrast(c.ring, c.background) >= ICON_CONTRAST - 0.01);
                assert!(contrast(c.primary_foreground, c.primary) >= TEXT_CONTRAST - 0.01);
            }
        }
    }
}
