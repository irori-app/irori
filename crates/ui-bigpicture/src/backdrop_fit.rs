//! How much of the screen's height a game's art takes when it is much wider
//! than the screen, such as SteamGridDB and Steam library heroes (about 3:1).
//! Filling the screen with one cuts off almost half of its width.

use gpui_kit::{
    App, Div, Hsla, Img, InteractiveElement as _, ObjectFit, ParentElement as _, SharedString,
    Styled as _, StyledImage as _, Window, div, linear_color_stop, linear_gradient, relative,
};
use irori_ui::i18n::t;
use irori_ui::style::{art_tint, visible_size};

use crate::hooks::PickerOption;

/// Art at least twice as wide as it is tall (`height / width`). Regular
/// wallpapers, 16:9 or 16:10, always fill the screen.
const WIDE_ART: f32 = 0.5;
/// Least share of the screen's height wide art takes. Shown whole, it would
/// cover about half of a 16:9 screen, so its sides give up a little instead.
const MIN_HEIGHT_SHARE: f32 = 0.75;

/// User-facing choice of how wide art fits the screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum BackdropFit {
    /// The whole screen, cutting the art's sides.
    #[default]
    Fill,
    /// Most of the art's width, at a size that still dresses the screen.
    Balanced,
    /// The art's whole width, however low that leaves it.
    Whole,
}

impl BackdropFit {
    pub const ALL: [Self; 3] = [Self::Fill, Self::Balanced, Self::Whole];

    /// Parse `BigPicturePrefs::backdrop_fit`. Values from a newer version
    /// count as [`Self::Fill`].
    pub fn from_pref(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("balanced") => Self::Balanced,
            Some("whole") => Self::Whole,
            _ => Self::Fill,
        }
    }

    /// Value stored in `BigPicturePrefs::backdrop_fit`.
    pub fn to_pref(self) -> Option<String> {
        match self {
            Self::Fill => None,
            Self::Balanced => Some("balanced".into()),
            Self::Whole => Some("whole".into()),
        }
    }

    pub fn label(self) -> SharedString {
        t(match self {
            Self::Balanced => "bigpicture.editor.backdrop_fit_balanced",
            Self::Whole => "bigpicture.editor.backdrop_fit_whole",
            Self::Fill => "bigpicture.editor.backdrop_fit_fill",
        })
    }

    pub fn description(self) -> SharedString {
        t(match self {
            Self::Balanced => "bigpicture.editor.backdrop_fit_balanced_desc",
            Self::Whole => "bigpicture.editor.backdrop_fit_whole_desc",
            Self::Fill => "bigpicture.editor.backdrop_fit_fill_desc",
        })
    }

    /// The Appearance picker's choices, with `current` marked.
    pub fn options(current: Self) -> Vec<PickerOption> {
        Self::ALL
            .into_iter()
            .map(|fit| PickerOption {
                label: fit.label(),
                subtitle: Some(fit.description()),
                selected: fit == current,
                ..Default::default()
            })
            .collect()
    }
}

/// Share of the screen's height for art of `aspect` (`height / width`) laid
/// along the top edge, across the whole width. `None` when the art should
/// fill the screen: `fit` asks for it, it isn't wide, its shape isn't known
/// yet, or filling the screen doesn't cut its sides.
pub fn wide_art_height_share(
    fit: BackdropFit,
    aspect: Option<f32>,
    (screen_w, screen_h): (f32, f32),
) -> Option<f32> {
    let least = match fit {
        BackdropFit::Balanced => MIN_HEIGHT_SHARE,
        BackdropFit::Whole => 0.0,
        BackdropFit::Fill => return None,
    };
    let aspect = aspect.filter(|a| *a > 0.0 && *a <= WIDE_ART)?;
    if screen_w <= 0.0 || screen_h <= 0.0 {
        return None;
    }
    let whole = aspect * screen_w / screen_h;
    (whole < 1.0).then(|| whole.max(least))
}

/// Where the lower edge of wide art starts to fade, as a share of its height.
const WIDE_ART_FADE_START: f32 = 0.62;
/// How strongly the art's own colour shows below wide art.
const WIDE_ART_TINT: f32 = 0.22;

/// Art much wider than the screen, laid along its top edge instead of filling
/// it, and what is needed to fade its lower edge out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WideArt {
    height_share: f32,
    below: Hsla,
}

impl WideArt {
    /// `None` when the art at `url` should fill the screen, see
    /// [`wide_art_height_share`].
    pub fn of(
        url: &str,
        fit: BackdropFit,
        size_px: (u32, u32),
        art_opacity: f32,
        bg: Hsla,
        cx: &mut App,
    ) -> Option<Self> {
        let screen = (size_px.0 as f32, size_px.1 as f32);
        let height_share =
            wide_art_height_share(fit, irori_ui::art::cached_aspect(url, cx), screen)?;
        let art_rgb = irori_ui::art::ambient(url, cx).map(|a| a.rgb);
        let below = art_rgb.map_or(bg, |rgb| {
            bg.blend(art_tint(rgb, cx).opacity(WIDE_ART_TINT * art_opacity))
        });
        Some(Self {
            height_share,
            below,
        })
    }

    /// `art` along the top edge, its lower part fading into the colour that
    /// fills the rest. The fade is painted over the art at full strength, so
    /// see-through art leaves no edge either.
    pub fn layer(self, art: Div, bg: Hsla) -> Div {
        let fade = linear_gradient(
            180.,
            linear_color_stop(self.below.opacity(0.), WIDE_ART_FADE_START),
            linear_color_stop(self.below, 1.),
        );
        full_layer().bg(self.below).child(
            div()
                .debug_selector(|| "bp-wide-backdrop".into())
                .absolute()
                .top_0()
                .left_0()
                .w_full()
                .h(relative(self.height_share))
                .overflow_hidden()
                .bg(bg)
                .child(art)
                .child(div().absolute().inset_0().bg(fade)),
        )
    }
}

/// A layer over the whole screen.
pub fn full_layer() -> Div {
    div().absolute().inset_0().size_full()
}

/// `img` filling its parent, cropped where the shapes differ.
pub fn cover_img(img: Img) -> Img {
    img.absolute()
        .inset_0()
        .size_full()
        .object_fit(ObjectFit::Cover)
}

/// Size in physical pixels of art that fills the screen.
pub fn hero_size_px(window: &Window) -> (u32, u32) {
    let vis = visible_size(window);
    let scale = window.scale_factor();
    capped_size(f32::from(vis.width) * scale, f32::from(vis.height) * scale)
}

/// At most 3840×2160, keeping the screen's shape: a 5120×1440 screen cut to
/// 3840×1440 would pass for one that wide art doesn't fill.
fn capped_size(width: f32, height: f32) -> (u32, u32) {
    let shrink = (3840.0 / width).min(2160.0 / height).min(1.0);
    (
        (width * shrink).round().max(640.0) as u32,
        (height * shrink).round().max(360.0) as u32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERO: Option<f32> = Some(1240.0 / 3840.0);

    /// Share of the art's width that shows at `share` of the screen's height.
    fn visible_width(share: f32, screen: (f32, f32)) -> f32 {
        (1240.0 / 3840.0) * screen.0 / screen.1 / share
    }

    #[test]
    fn heroes_keep_most_of_their_width_on_every_screen() {
        for (screen, least) in [
            ((1280.0, 800.0), 0.68),
            ((1920.0, 1080.0), 0.76),
            ((2560.0, 1080.0), 0.99),
            ((3440.0, 1440.0), 0.99),
        ] {
            let share = wide_art_height_share(BackdropFit::Balanced, HERO, screen).unwrap_or(1.0);
            assert!(
                (MIN_HEIGHT_SHARE..1.0).contains(&share),
                "{screen:?}: {share}"
            );
            let shown = visible_width(share, screen);
            assert!((least..=1.001).contains(&shown), "{screen:?}: {shown}");
        }
    }

    #[test]
    fn whole_shows_all_of_a_hero_and_fill_none_of_the_band() {
        for screen in [(1280.0, 800.0), (1920.0, 1080.0), (2560.0, 1080.0)] {
            let share = wide_art_height_share(BackdropFit::Whole, HERO, screen).expect("a band");
            assert!((visible_width(share, screen) - 1.0).abs() < 0.001);
            assert_eq!(wide_art_height_share(BackdropFit::Fill, HERO, screen), None);
        }
        let wallpaper = Some(9.0 / 16.0);
        for fit in BackdropFit::ALL {
            assert_eq!(wide_art_height_share(fit, wallpaper, (1280.0, 800.0)), None);
        }
    }

    #[test]
    fn unknown_saved_values_fill_the_screen() {
        for fit in BackdropFit::ALL {
            assert_eq!(BackdropFit::from_pref(fit.to_pref().as_deref()), fit);
        }
        for raw in [None, Some(""), Some("future_fit")] {
            assert_eq!(BackdropFit::from_pref(raw), BackdropFit::Fill);
        }
    }

    #[test]
    fn a_super_ultrawide_screen_is_already_filled_by_a_hero() {
        assert_eq!(
            wide_art_height_share(BackdropFit::Balanced, HERO, (5120.0, 1440.0)),
            None
        );
    }

    #[test]
    fn capping_the_size_keeps_the_shape_of_the_screen() {
        assert_eq!(capped_size(1920.0, 1080.0), (1920, 1080));
        assert_eq!(capped_size(5120.0, 2880.0), (3840, 2160));
        let (w, h) = capped_size(5120.0, 1440.0);
        assert_eq!((w, h), (3840, 1080));
        assert_eq!(
            wide_art_height_share(BackdropFit::Balanced, HERO, (w as f32, h as f32)),
            None
        );
    }

    #[test]
    fn regular_wallpapers_and_unknown_shapes_fill_the_screen() {
        for screen in [(1280.0, 800.0), (1920.0, 1080.0), (5120.0, 1440.0)] {
            for aspect in [Some(9.0 / 16.0), Some(10.0 / 16.0), Some(1.5), None] {
                assert_eq!(
                    wide_art_height_share(BackdropFit::Balanced, aspect, screen),
                    None,
                    "{aspect:?}"
                );
            }
        }
    }

    #[test]
    fn broken_sizes_fill_the_screen() {
        for aspect in [Some(0.0), Some(-1.0), Some(f32::NAN)] {
            assert_eq!(
                wide_art_height_share(BackdropFit::Balanced, aspect, (1920.0, 1080.0)),
                None
            );
        }
        assert_eq!(
            wide_art_height_share(BackdropFit::Balanced, HERO, (0.0, 0.0)),
            None
        );
    }
}
