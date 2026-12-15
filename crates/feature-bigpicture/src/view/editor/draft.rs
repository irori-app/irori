//! Curated Theme Editor draft logic: 4 visual controls (`Theme`, `Layout`,
//! `Accent`, `Backdrop`) plus `Home shelves` toggles.

use gpui_kit::SharedString;
use gpui_kit::assets::IconName;
use irori_ui::i18n::t;

use crate::theme::{Background, Rgb, ShelfKind, Theme};

/// Default dark background used when synthesizing a gradient for a theme whose
/// palette leaves the background unset.
const DEFAULT_BG: Rgb = Rgb([0x0b, 0x0d, 0x12]);

/// Curated backdrop kinds offered in the Theme Editor picker.
pub(in crate::view) const BACKDROP_KINDS: [&str; 3] = ["art", "gradient", "solid"];

/// Accent colour choices offered in the Theme Editor picker: theme default
/// (`None`) followed by twelve evenly spaced hues around the colour wheel.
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

/// A row in the curated Theme Editor sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditorRow {
    Theme,
    Layout,
    Accent,
    Backdrop,
    Shelf(ShelfKind),
    Delete,
}

impl EditorRow {
    pub(super) fn id(self) -> SharedString {
        match self {
            EditorRow::Shelf(kind) => format!("bp-editor-shelf-{}", kind.id()).into(),
            other => format!("bp-editor-{other:?}").to_lowercase().into(),
        }
    }

    pub(in crate::view) fn label(self) -> SharedString {
        match self {
            EditorRow::Shelf(kind) => kind.label(),
            EditorRow::Theme => t("bigpicture.editor.theme"),
            EditorRow::Layout => t("bigpicture.editor.layout"),
            EditorRow::Accent => t("bigpicture.editor.accent"),
            EditorRow::Backdrop => t("bigpicture.editor.backdrop"),
            EditorRow::Delete => t("bigpicture.editor.delete"),
        }
    }

    /// Whether activating this row opens the centered selector picker modal.
    pub(super) fn is_picker(self) -> bool {
        matches!(
            self,
            EditorRow::Theme | EditorRow::Layout | EditorRow::Accent | EditorRow::Backdrop
        )
    }

    pub(super) fn icon(self) -> Option<IconName> {
        match self {
            EditorRow::Delete => Some(IconName::Trash),
            _ => None,
        }
    }
}

/// Apply an accent override to `theme`, keeping gradient backdrops in sync.
pub(super) fn set_draft_accent(theme: &mut Theme, accent: Option<Rgb>) {
    theme.palette.accent = accent;
    if matches!(theme.background, Background::Gradient { .. }) {
        theme.background = gradient_for(theme);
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

/// Toggle a built-in shelf on or off, preserving canonical editor order.
pub(super) fn toggle_draft_shelf(theme: &mut Theme, kind: ShelfKind) {
    match theme.shelves.iter().position(|s| *s == kind) {
        Some(ix) => {
            theme.shelves.remove(ix);
        }
        None => {
            let order = |k: &ShelfKind| ShelfKind::ALL.iter().position(|a| a == k);
            let at = theme
                .shelves
                .iter()
                .position(|s| order(s) > order(&kind))
                .unwrap_or(theme.shelves.len());
            theme.shelves.insert(at, kind);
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
    fn draft_helpers_apply_accent_backdrop_and_ordered_shelves() {
        let mut theme = Theme::default();
        assert_eq!(theme.shelves, vec![ShelfKind::Installed]);

        toggle_draft_shelf(&mut theme, ShelfKind::PlanToPlay);
        toggle_draft_shelf(&mut theme, ShelfKind::Favourites);
        assert_eq!(
            theme.shelves,
            vec![
                ShelfKind::Favourites,
                ShelfKind::Installed,
                ShelfKind::PlanToPlay,
            ]
        );
        toggle_draft_shelf(&mut theme, ShelfKind::Favourites);
        assert!(!theme.shelves.contains(&ShelfKind::Favourites));

        set_draft_backdrop(&mut theme, "gradient");
        assert!(matches!(theme.background, Background::Gradient { .. }));
        set_draft_accent(&mut theme, Some(Rgb([0xff, 0x8a, 0x3d])));
        assert_eq!(theme.palette.accent, Some(Rgb([0xff, 0x8a, 0x3d])));
        assert!(matches!(theme.background, Background::Gradient { .. }));

        set_draft_backdrop(&mut theme, "solid");
        assert_eq!(theme.background, Background::Solid);
        set_draft_backdrop(&mut theme, "art");
        assert_eq!(theme.background, Background::Art);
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
