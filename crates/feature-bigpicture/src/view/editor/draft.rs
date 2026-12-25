//! Curated Appearance editor draft logic: `Layout`, `Colour scheme`, `Accent`,
//! `Background`, `Home shelves` (5 primary shelves), and `Reset to defaults`.

use gpui_kit::SharedString;
use irori_ui::i18n::{t, t_args};
pub(in crate::view) use irori_ui_bigpicture::theme::looks::{
    accent_from_hue, accent_options, cover_shape_label,
};
pub(crate) use irori_ui_bigpicture::types::EditorRow;

use crate::layout::HomeLayout;
use crate::theme::store::ThemeRef;
use crate::theme::{Background, CoverShape, Rgb, ShelfKind, Theme, gallery};

/// Default dark background used when synthesizing a gradient for a scheme whose
/// palette leaves the background unset.
const DEFAULT_BG: Rgb = Rgb([0x0b, 0x0d, 0x12]);

/// Curated backdrop kinds offered in the Appearance picker.
pub(in crate::view) const BACKDROP_KINDS: [&str; 3] = ["art", "gradient", "solid"];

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

/// Undo/cancel snapshot of the Appearance editor state.
#[derive(Clone, PartialEq)]
pub(crate) struct EditorSnapshot {
    source: ThemeRef,
    base: Theme,
    layout: HomeLayout,
    cover_shape: Option<CoverShape>,
    accent: Option<Rgb>,
    auto_accent: bool,
    expand_focused_cover: bool,
    backdrop: Option<String>,
    shelves: Option<Vec<ShelfKind>>,
}

/// Changes the editor can undo.
const UNDO_STEPS: usize = 100;

/// The Appearance editor's live state while open over Home.
pub(in crate::view) struct Editor {
    pub(crate) base: Theme,
    pub(crate) draft: Theme,
    pub(crate) layout: HomeLayout,
    pub(crate) source: ThemeRef,
    pub(crate) cover_shape_override: Option<CoverShape>,
    pub(crate) accent_override: Option<Rgb>,
    pub(crate) auto_accent: bool,
    pub(crate) expand_focused_cover: bool,
    pub(crate) sound_pack: Option<String>,
    pub(crate) backdrop_override: Option<String>,
    pub(crate) shelves_override: Option<Vec<ShelfKind>>,
    pub(crate) ix: usize,
    pub(crate) history: Vec<EditorSnapshot>,
    pub(crate) undone: Vec<EditorSnapshot>,
}

impl Editor {
    pub(crate) fn rows(&self) -> Vec<EditorRow> {
        let mut rows = vec![
            EditorRow::Looks,
            EditorRow::Layout,
            EditorRow::CoverShape,
            EditorRow::Theme,
            EditorRow::Accent,
            EditorRow::ExpandCover,
            EditorRow::Backdrop,
            EditorRow::HomeShelves,
            EditorRow::SoundPack,
            EditorRow::Reset,
        ];
        if matches!(self.source, ThemeRef::User(_)) {
            rows.push(EditorRow::Delete);
        }
        rows
    }

    pub(in crate::view) fn snapshot(&self) -> EditorSnapshot {
        EditorSnapshot {
            source: self.source.clone(),
            base: self.base.clone(),
            layout: self.layout,
            cover_shape: self.cover_shape_override,
            accent: self.accent_override,
            auto_accent: self.auto_accent,
            expand_focused_cover: self.expand_focused_cover,
            backdrop: self.backdrop_override.clone(),
            shelves: self.shelves_override.clone(),
        }
    }

    pub(in crate::view) fn apply_snapshot(&mut self, snap: EditorSnapshot) {
        self.source = snap.source;
        self.base = snap.base;
        self.layout = snap.layout;
        self.cover_shape_override = snap.cover_shape;
        self.accent_override = snap.accent;
        self.auto_accent = snap.auto_accent;
        self.expand_focused_cover = snap.expand_focused_cover;
        self.backdrop_override = snap.backdrop;
        self.shelves_override = snap.shelves;
        self.rebuild_draft();
    }

    fn rebuild_draft(&mut self) {
        let mut draft = apply_appearance_overrides(
            self.base.clone(),
            self.accent_override,
            self.backdrop_override.as_deref(),
            self.shelves_override.as_deref(),
        );
        if let Some(shape) = self.cover_shape_override {
            draft.covers.shape = shape;
        }
        self.draft = draft;
    }

    pub(in crate::view) fn record(&mut self, rebuild: bool, f: impl FnOnce(&mut Self)) -> bool {
        let before = self.snapshot();
        f(self);
        if rebuild {
            self.rebuild_draft();
        }
        self.history.push(before);
        if self.history.len() > UNDO_STEPS {
            self.history.remove(0);
        }
        self.undone.clear();
        true
    }

    pub(super) fn set_scheme(&mut self, source: ThemeRef, base: Theme) -> bool {
        if self.source == source && self.accent_override.is_none() {
            return false;
        }
        self.record(true, |s| {
            s.source = source;
            s.base = base;
            s.accent_override = None;
        })
    }

    pub(super) fn reset_to_defaults(&mut self) -> bool {
        let default_ref = ThemeRef::BuiltIn(gallery::DEFAULT_ID.into());
        if self.layout == HomeLayout::default()
            && self.source == default_ref
            && self.cover_shape_override.is_none()
            && self.accent_override.is_none()
            && !self.auto_accent
            && !self.expand_focused_cover
            && self.backdrop_override.is_none()
            && self.shelves_override.is_none()
        {
            return false;
        }
        self.record(true, |s| {
            s.layout = HomeLayout::default();
            s.source = default_ref;
            s.base = gallery::all()[0].theme.clone();
            s.cover_shape_override = None;
            s.accent_override = None;
            s.auto_accent = false;
            s.expand_focused_cover = false;
            s.backdrop_override = None;
            s.shelves_override = None;
        })
    }

    pub(super) fn swap_history(&mut self, forward: bool) -> bool {
        let Some(target) = (if forward {
            self.undone.pop()
        } else {
            self.history.pop()
        }) else {
            return false;
        };
        let snap = self.snapshot();
        if forward {
            self.history.push(snap);
        } else {
            self.undone.push(snap);
        }
        self.apply_snapshot(target);
        true
    }

    /// The text of `row`'s value.
    pub(super) fn value(&self, row: EditorRow) -> Option<SharedString> {
        let theme = &self.draft;
        Some(match row {
            EditorRow::Looks => t("bigpicture.editor.looks_choose"),
            EditorRow::Layout => self.layout.label(),
            EditorRow::CoverShape => cover_shape_label(theme.covers.shape),
            EditorRow::Theme => match &self.source {
                ThemeRef::BuiltIn(id) if id == gallery::DEFAULT_ID => {
                    t("bigpicture.editor.scheme_follow_app")
                }
                _ => self.base.name.clone().into(),
            },
            EditorRow::Accent => {
                if self.auto_accent {
                    t("bigpicture.editor.accent_auto")
                } else {
                    match self.accent_override {
                        Some(c) => SharedString::from(c.hex()),
                        None => t("bigpicture.editor.color_default"),
                    }
                }
            }
            EditorRow::ExpandCover => t(if self.expand_focused_cover {
                "bigpicture.toggle.on"
            } else {
                "bigpicture.toggle.off"
            }),
            EditorRow::Backdrop => theme.background.label(),
            EditorRow::HomeShelves => {
                let count = ShelfKind::PRIMARY
                    .iter()
                    .filter(|k| theme.shelves.contains(k))
                    .count();
                if count == 0 {
                    t("bigpicture.editor.shelves_none")
                } else {
                    t_args(
                        "bigpicture.editor.shelves_count",
                        &[("count", count.to_string().as_str())],
                    )
                }
            }
            EditorRow::SoundPack => self
                .sound_pack
                .as_deref()
                .map(|p| irori_ui::ambient_media::display_name(std::path::Path::new(p)))
                .unwrap_or_else(|| t("bigpicture.editor.color_default")),
            EditorRow::Reset | EditorRow::Delete => return None,
        })
    }

    /// The colour a row shows as a swatch.
    pub(super) fn swatch(&self, row: EditorRow) -> Option<Rgb> {
        match row {
            EditorRow::Accent => self.accent_override,
            EditorRow::Theme => self.base.palette.accent,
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
mod tests;
