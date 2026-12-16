//! Curated Appearance editor draft logic: `Layout`, `Colour scheme`, `Accent`,
//! `Background`, `Home shelves` (5 primary shelves), and `Reset to defaults`.

use gpui_kit::SharedString;
use gpui_kit::assets::IconName;
use irori_ui::i18n::t;

use crate::theme::{Background, Rgb, ShelfKind, Theme};

/// Default dark background used when synthesizing a gradient for a scheme whose
/// palette leaves the background unset.
const DEFAULT_BG: Rgb = Rgb([0x0b, 0x0d, 0x12]);

/// Curated backdrop kinds offered in the Appearance picker.
pub(in crate::view) const BACKDROP_KINDS: [&str; 3] = ["art", "gradient", "solid"];

/// Accent colour choices offered in the Appearance picker: colour scheme
/// default (`None`) followed by twelve evenly spaced hues around the colour
/// wheel.
pub(in crate::view) fn accent_options() -> Vec<Option<Rgb>> {
    let mut out = Vec::with_capacity(13);
    out.push(None);
    for i in 0..12 {
        out.push(Some(Rgb::from_hsl(i as f32 * 30.0 + 10.0, 0.85, 0.6)));
    }
    out
}

/// A gradient derived from the theme's background and accent colours.
pub(super) fn gradient_for(theme: &Theme) -> Background {
    let from = theme.palette.background.unwrap_or(DEFAULT_BG);
    let hue = theme
        .palette
        .accent
        .map(|a| a.hsla().h * 360.0)
        .unwrap_or(270.0);
    let light = from.hsla().l > 0.5;
    let to = Rgb::from_hsl(hue, 0.5, if light { 0.82 } else { 0.22 });
    Background::Gradient {
        from,
        to,
        angle: 160,
    }
}

/// Apply direct Big Picture appearance overrides (`UiPrefs`) on top of a base
/// colour scheme or external `.irori-theme.json` theme.
pub(in crate::view) fn apply_appearance_overrides(
    mut base: Theme,
    accent: Option<Rgb>,
    backdrop: Option<&str>,
    shelves: Option<&[ShelfKind]>,
) -> Theme {
    if let Some(rgb) = accent {
        base.palette.accent = Some(rgb);
    }
    if let Some(kind) = backdrop {
        set_draft_backdrop(&mut base, kind);
    } else if matches!(base.background, Background::Gradient { .. }) {
        base.background = gradient_for(&base);
    }
    if let Some(list) = shelves {
        base.shelves = list.to_vec();
    }
    base
}

/// A row in the Appearance editor sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditorRow {
    Layout,
    Theme,
    Accent,
    Backdrop,
    HomeShelves,
    Reset,
    Delete,
}

impl EditorRow {
    pub(super) fn id(self) -> SharedString {
        match self {
            EditorRow::HomeShelves => "bp-editor-home-shelves".into(),
            other => format!("bp-editor-{other:?}").to_lowercase().into(),
        }
    }

    pub(in crate::view) fn label(self) -> SharedString {
        match self {
            EditorRow::Layout => t("bigpicture.editor.layout"),
            EditorRow::Theme => t("bigpicture.editor.colour_scheme"),
            EditorRow::Accent => t("bigpicture.editor.accent"),
            EditorRow::Backdrop => t("bigpicture.editor.backdrop"),
            EditorRow::HomeShelves => t("bigpicture.editor.home_shelves"),
            EditorRow::Reset => t("bigpicture.editor.reset_defaults"),
            EditorRow::Delete => t("bigpicture.editor.delete"),
        }
    }

    /// Whether activating this row opens the centered selector picker modal.
    pub(super) fn is_picker(self) -> bool {
        matches!(
            self,
            EditorRow::Layout
                | EditorRow::Theme
                | EditorRow::Accent
                | EditorRow::Backdrop
                | EditorRow::HomeShelves
        )
    }

    pub(super) fn icon(self) -> Option<IconName> {
        match self {
            EditorRow::Reset => Some(IconName::RotateCcw),
            EditorRow::Delete => Some(IconName::Trash),
            _ => None,
        }
    }
}

/// Apply one of the curated backdrop kinds (`"art"`, `"gradient"`, `"solid"`).
pub(super) fn set_draft_backdrop(theme: &mut Theme, kind: &str) {
    theme.background = match kind {
        "gradient" => gradient_for(theme),
        "solid" => Background::Solid,
        _ => Background::Art,
    };
}

/// Toggle a shelf on or off inside `shelves`, preserving canonical order.
pub(super) fn toggle_shelf_in_list(shelves: &mut Vec<ShelfKind>, kind: ShelfKind) {
    match shelves.iter().position(|s| *s == kind) {
        Some(ix) => {
            shelves.remove(ix);
        }
        None => {
            let order = |k: &ShelfKind| ShelfKind::ALL.iter().position(|a| a == k);
            let at = shelves
                .iter()
                .position(|s| order(s) > order(&kind))
                .unwrap_or(shelves.len());
            shelves.insert(at, kind);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curated_accent_options_include_default_and_twelve_hues() {
        let opts = accent_options();
        assert_eq!(opts.len(), 13);
        assert_eq!(opts[0], None);
        assert!(opts[1..].iter().all(Option::is_some));
    }

    #[test]
    fn overrides_apply_accent_backdrop_and_ordered_shelves() {
        let base = Theme::default();
        let mut shelves = base.shelves.clone();
        assert_eq!(shelves, vec![ShelfKind::Installed]);

        toggle_shelf_in_list(&mut shelves, ShelfKind::Systems);
        toggle_shelf_in_list(&mut shelves, ShelfKind::Favourites);
        assert_eq!(
            shelves,
            vec![
                ShelfKind::Favourites,
                ShelfKind::Installed,
                ShelfKind::Systems,
            ]
        );
        toggle_shelf_in_list(&mut shelves, ShelfKind::Favourites);
        assert!(!shelves.contains(&ShelfKind::Favourites));

        let accent = Some(Rgb([0xff, 0x8a, 0x3d]));
        let applied =
            apply_appearance_overrides(base.clone(), accent, Some("gradient"), Some(&shelves));
        assert_eq!(applied.palette.accent, accent);
        assert!(matches!(applied.background, Background::Gradient { .. }));
        assert_eq!(applied.shelves, shelves);

        let solid = apply_appearance_overrides(base, None, Some("solid"), None);
        assert_eq!(solid.background, Background::Solid);
    }

    #[test]
    fn gradients_follow_the_theme_colours() {
        let mut theme = Theme::default();
        theme.palette.background = Some(Rgb([0xf3, 0xed, 0xe2]));
        let Background::Gradient { from, to, .. } = gradient_for(&theme) else {
            panic!("a gradient");
        };
        assert_eq!(from, Rgb([0xf3, 0xed, 0xe2]));
        assert!(to.hsla().l > 0.5, "light themes get a light gradient");
    }
}
