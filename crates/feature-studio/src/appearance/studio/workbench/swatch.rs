//! Two slots cover the original and the working draft. Keep them on the
//! editor so closing the sheet releases all colour state.
use super::*;
use crate::host::style::{TEXT_CONTRAST, contrast, legible_towards};
use gpui_kit::{Hsla, Rgba, black, rgb, white};
use irori_packs::ThemeSeed;

type Colors = (Rgba, Rgba, Rgba, Hsla);

#[derive(Default)]
pub(super) struct Swatches(std::cell::RefCell<[Option<(ThemeSeed, bool, Colors)>; 2]>);

impl Swatches {
    pub(super) fn colors(&self, design: &Design, big: bool, light: bool) -> Colors {
        let seed = if big {
            &design.draft.screen.seed
        } else {
            &design.draft.desktop.seed
        };
        let mut entries = self.0.borrow_mut();
        if let Some((_, _, colors)) = entries
            .iter()
            .flatten()
            .find(|(s, l, _)| s == seed && *l == light)
        {
            return *colors;
        }
        let result = resolve(seed, light);
        entries.rotate_right(1);
        entries[0] = Some((seed.clone(), light, result));
        result
    }
}

fn resolve(seed: &ThemeSeed, light: bool) -> Colors {
    let (mut panel, mut fg, mut bg) = if light {
        (rgb(0xe3e7ed), rgb(0x19212b), rgb(0xf6f8fa))
    } else {
        (rgb(0x232830), rgb(0xe6ebf2), rgb(0x111419))
    };
    let swatch = crate::palette::seed_swatch_colors(seed);
    if let Some(s) = swatch
        && !light
    {
        let on = [s.surface, s.background];
        let reads = |c| on.iter().all(|o| contrast(c, *o) >= TEXT_CONTRAST);
        // A draft may be unfinished. Do not adopt an authored background
        // pair that cannot share one legible text colour.
        if let Some(target) = [s.foreground, white(), black()]
            .into_iter()
            .find(|c| reads(*c))
        {
            panel = s.surface.to_rgb();
            bg = s.background.to_rgb();
            fg = legible_towards(s.foreground, &on, TEXT_CONTRAST, target).to_rgb();
        }
    }
    let accent = legible_towards(
        swatch.map_or(fg.into(), |s| s.accent),
        &[panel.into(), bg.into()],
        TEXT_CONTRAST,
        fg.into(),
    );
    (panel, fg, bg, accent)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_tracks_both_palettes_without_changing_unfinished_drafts() {
        let mut design = Design::template().unwrap();
        let swatches = Swatches::default();
        let original = swatches.colors(&design, false, false);
        let screen = swatches.colors(&design, true, false);
        let seed = &mut design.draft.desktop.seed;
        seed.background = "#000000".into();
        seed.surface = "#141414".into();
        seed.foreground = "#FFFFFF".into();
        let changed = swatches.colors(&design, false, false);
        assert_eq!(changed.2, rgb(0));
        assert_ne!(changed, original);
        assert_eq!(screen, swatches.colors(&design, true, false));
        assert_eq!(changed, swatches.colors(&design, false, false));
        assert_ne!(changed, swatches.colors(&design, false, true));
        design.draft.desktop.seed.foreground = "#0A0A0A".into();
        let (panel, fg, bg, accent) = swatches.colors(&design, false, false);
        for surface in [panel, bg] {
            for ink in [Hsla::from(fg), accent] {
                assert!(contrast(ink, surface.into()) >= TEXT_CONTRAST);
            }
        }
        assert_eq!(design.draft.desktop.seed.foreground, "#0A0A0A");
    }
}
