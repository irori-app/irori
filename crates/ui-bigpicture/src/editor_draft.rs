//! Pure Appearance editor draft state and override helpers: `Layout`, `Colour
//! scheme`, `Accent`, `Background`, `Artwork blur`, `Artwork opacity`, `Artwork
//! fit`, `Home shelves`, `Custom sound pack`, undo/redo snapshots, and `Reset to defaults`.

use gpui_kit::SharedString;
use irori_settings_schema::settings::AnimatedArtworkMode;
use irori_ui::i18n::{t, t_args};

use crate::animated_art::{animated_artwork_label, mode_at_index};
use crate::backdrop_fit::BackdropFit;
use crate::backdrop_style::{BACKDROP_OPACITY_PRESETS, BackdropBlur, backdrop_opacity_label};
use crate::layout::HomeLayout;
pub use crate::theme::looks::{LookPreset, accent_from_hue, accent_options, cover_shape_label};
use crate::theme::store::ThemeRef;
use crate::theme::{Background, CoverShape, Rgb, ShelfKind, Theme, gallery};
pub use crate::types::EditorRow;

/// Default dark background used when synthesizing a gradient for a scheme whose
/// palette leaves the background unset.
const DEFAULT_BG: Rgb = Rgb([0x0b, 0x0d, 0x12]);

/// Curated backdrop kinds offered in the Appearance picker.
pub const BACKDROP_KINDS: [&str; 3] = ["art", "gradient", "solid"];

/// A gradient derived from the theme's background and accent colours.
pub fn gradient_for(theme: &Theme) -> Background {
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
pub fn apply_appearance_overrides(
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
pub struct EditorSnapshot {
    source: ThemeRef,
    base: Theme,
    layout: HomeLayout,
    cover_shape: Option<CoverShape>,
    accent: Option<Rgb>,
    auto_accent: bool,
    expand_focused_cover: bool,
    backdrop: Option<String>,
    backdrop_blur: BackdropBlur,
    backdrop_opacity: Option<u8>,
    backdrop_fit: BackdropFit,
    animated_artwork: AnimatedArtworkMode,
    shelves: Option<Vec<ShelfKind>>,
}

/// Changes the editor can undo.
const UNDO_STEPS: usize = 100;

/// Active pane inside Big Picture's Appearance sheet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum EditorPane {
    #[default]
    Settings,
    Packs,
}

/// The Appearance editor's live state while open over Home.
pub struct Editor {
    pub pane: EditorPane,
    pub packs_ix: usize,
    pub base: Theme,
    pub draft: Theme,
    pub layout: HomeLayout,
    pub source: ThemeRef,
    pub cover_shape_override: Option<CoverShape>,
    pub accent_override: Option<Rgb>,
    pub auto_accent: bool,
    pub expand_focused_cover: bool,
    pub sound_pack: Option<String>,
    pub backdrop_override: Option<String>,
    pub backdrop_blur: BackdropBlur,
    pub backdrop_opacity: Option<u8>,
    pub backdrop_fit: BackdropFit,
    pub animated_artwork: AnimatedArtworkMode,
    pub shelves_override: Option<Vec<ShelfKind>>,
    pub ix: usize,
    pub history: Vec<EditorSnapshot>,
    pub undone: Vec<EditorSnapshot>,
}

impl Editor {
    pub fn rows(&self) -> Vec<EditorRow> {
        let mut rows = vec![
            EditorRow::Looks,
            EditorRow::Layout,
            EditorRow::CoverShape,
            EditorRow::Theme,
            EditorRow::Accent,
            EditorRow::ExpandCover,
            EditorRow::Backdrop,
        ];
        if matches!(self.draft.background, Background::Art) {
            rows.push(EditorRow::BackdropBlur);
            rows.push(EditorRow::BackdropOpacity);
            rows.push(EditorRow::BackdropFit);
        }
        rows.extend([
            EditorRow::AnimatedArtwork,
            EditorRow::HomeShelves,
            EditorRow::SoundPack,
            EditorRow::Reset,
        ]);
        if matches!(self.source, ThemeRef::User(_)) {
            rows.push(EditorRow::Delete);
        }
        rows
    }

    pub fn snapshot(&self) -> EditorSnapshot {
        EditorSnapshot {
            source: self.source.clone(),
            base: self.base.clone(),
            layout: self.layout,
            cover_shape: self.cover_shape_override,
            accent: self.accent_override,
            auto_accent: self.auto_accent,
            expand_focused_cover: self.expand_focused_cover,
            backdrop: self.backdrop_override.clone(),
            backdrop_blur: self.backdrop_blur,
            backdrop_opacity: self.backdrop_opacity,
            backdrop_fit: self.backdrop_fit,
            animated_artwork: self.animated_artwork,
            shelves: self.shelves_override.clone(),
        }
    }

    pub fn apply_snapshot(&mut self, snap: EditorSnapshot) {
        self.source = snap.source;
        self.base = snap.base;
        self.layout = snap.layout;
        self.cover_shape_override = snap.cover_shape;
        self.accent_override = snap.accent;
        self.auto_accent = snap.auto_accent;
        self.expand_focused_cover = snap.expand_focused_cover;
        self.backdrop_override = snap.backdrop;
        self.backdrop_blur = snap.backdrop_blur;
        self.backdrop_opacity = snap.backdrop_opacity;
        self.backdrop_fit = snap.backdrop_fit;
        self.animated_artwork = snap.animated_artwork;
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

    pub fn record(&mut self, rebuild: bool, f: impl FnOnce(&mut Self)) -> bool {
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

    pub fn set_scheme(&mut self, source: ThemeRef, base: Theme) -> bool {
        if self.source == source && self.accent_override.is_none() {
            return false;
        }
        self.record(true, |s| {
            s.source = source;
            s.base = base;
            s.accent_override = None;
        })
    }

    pub fn reset_to_defaults(&mut self) -> bool {
        let default_ref = ThemeRef::BuiltIn(gallery::DEFAULT_ID.into());
        if self.layout == HomeLayout::default()
            && self.source == default_ref
            && self.cover_shape_override.is_none()
            && self.accent_override.is_none()
            && !self.auto_accent
            && !self.expand_focused_cover
            && self.backdrop_override.is_none()
            && self.backdrop_blur == BackdropBlur::Auto
            && self.backdrop_opacity.is_none()
            && self.backdrop_fit == BackdropFit::Fill
            && self.animated_artwork == AnimatedArtworkMode::Off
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
            s.backdrop_blur = BackdropBlur::Auto;
            s.backdrop_opacity = None;
            s.backdrop_fit = BackdropFit::Fill;
            s.animated_artwork = AnimatedArtworkMode::Off;
            s.shelves_override = None;
        })
    }

    pub fn swap_history(&mut self, forward: bool) -> bool {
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

    /// Return the curated [`LookPreset`] that matches every visual preset field
    /// of the current draft, or `None` once the user customizes any field.
    pub fn matched_look(&self) -> Option<LookPreset> {
        LookPreset::ALL.into_iter().find(|preset| {
            self.layout == preset.layout
                && self.draft.covers.shape == preset.cover_shape
                && self.source == ThemeRef::BuiltIn(preset.theme_id.into())
                && self.accent_override.is_none()
                && self.auto_accent == preset.auto_accent
                && self.expand_focused_cover == preset.expand_focused_cover
                && self.draft.background.kind() == preset.backdrop
                && self.backdrop_blur == preset.backdrop_blur
                && self.backdrop_opacity == preset.backdrop_opacity
        })
    }

    /// Apply a discrete picker choice to the draft. Returns `Some(nav_sounds)`
    /// when a `Looks` preset was applied so the caller can persist sound prefs.
    pub fn apply_choice(
        &mut self,
        row: EditorRow,
        ix: usize,
        theme_choice: Option<(ThemeRef, Theme)>,
    ) -> Option<irori_settings_schema::big_picture_prefs::NavSounds> {
        let mut preset_sounds = None;
        match row {
            EditorRow::Looks => {
                if let Some(&preset) = LookPreset::ALL.get(ix) {
                    let base = gallery::get(preset.theme_id)
                        .map(|b| b.theme.clone())
                        .unwrap_or_else(|| gallery::all()[0].theme.clone());
                    let src = ThemeRef::BuiltIn(preset.theme_id.into());
                    self.record(true, |s| {
                        s.layout = preset.layout;
                        s.cover_shape_override = Some(preset.cover_shape);
                        s.source = src;
                        s.base = base;
                        s.accent_override = None;
                        s.auto_accent = preset.auto_accent;
                        s.expand_focused_cover = preset.expand_focused_cover;
                        s.backdrop_override =
                            (preset.backdrop != "art").then(|| preset.backdrop.to_owned());
                        s.backdrop_blur = preset.backdrop_blur;
                        s.backdrop_opacity = preset.backdrop_opacity;
                    });
                    preset_sounds = Some(preset.nav_sounds);
                }
            }
            EditorRow::Layout => {
                if let Some(&l) = HomeLayout::VISIBLE.get(ix)
                    && self.layout != l
                {
                    self.record(false, |s| s.layout = l);
                }
            }
            EditorRow::CoverShape => {
                if let Some(&shape) = CoverShape::ALL.get(ix)
                    && self.cover_shape_override != Some(shape)
                {
                    self.record(true, |s| s.cover_shape_override = Some(shape));
                }
            }
            EditorRow::Theme => {
                if let Some((src, theme)) = theme_choice {
                    self.set_scheme(src, theme);
                }
            }
            EditorRow::Accent => {
                if ix == 0 {
                    if !self.auto_accent || self.accent_override.is_some() {
                        self.record(true, |s| {
                            s.auto_accent = true;
                            s.accent_override = None;
                        });
                    }
                } else if let Some(&a) = accent_options().get(ix - 1)
                    && (self.auto_accent || self.accent_override != a)
                {
                    self.record(true, |s| {
                        s.auto_accent = false;
                        s.accent_override = a;
                    });
                }
            }
            EditorRow::Backdrop => {
                if let Some(&k) = BACKDROP_KINDS.get(ix) {
                    let next = Some(k.to_owned());
                    if self.backdrop_override != next || self.draft.background.kind() != k {
                        self.record(true, |s| s.backdrop_override = next);
                    }
                }
            }
            EditorRow::BackdropBlur => {
                if let Some(&blur) = BackdropBlur::ALL.get(ix)
                    && self.backdrop_blur != blur
                {
                    self.record(false, |s| s.backdrop_blur = blur);
                }
            }
            EditorRow::BackdropOpacity => {
                if let Some(&pct) = BACKDROP_OPACITY_PRESETS.get(ix)
                    && self.backdrop_opacity != pct
                {
                    self.record(false, |s| s.backdrop_opacity = pct);
                }
            }
            EditorRow::BackdropFit => {
                if let Some(&fit) = BackdropFit::ALL.get(ix)
                    && self.backdrop_fit != fit
                {
                    self.record(false, |s| s.backdrop_fit = fit);
                }
            }
            EditorRow::AnimatedArtwork => {
                if let Some(mode) = mode_at_index(ix)
                    && self.animated_artwork != mode
                {
                    self.record(false, |s| s.animated_artwork = mode);
                }
            }
            EditorRow::HomeShelves => {
                if let Some(&k) = ShelfKind::PRIMARY.get(ix) {
                    self.record(true, |s| {
                        let mut shelves = s
                            .shelves_override
                            .clone()
                            .unwrap_or_else(|| s.draft.shelves.clone());
                        toggle_shelf_in_list(&mut shelves, k);
                        s.shelves_override = Some(shelves);
                    });
                }
            }
            EditorRow::ExpandCover
            | EditorRow::SoundPack
            | EditorRow::Reset
            | EditorRow::Delete => {}
        }
        preset_sounds
    }

    /// The text of `row`'s value.
    pub fn value(&self, row: EditorRow) -> Option<SharedString> {
        let theme = &self.draft;
        Some(match row {
            EditorRow::Looks => self
                .matched_look()
                .map_or_else(|| t("bigpicture.editor.looks_custom"), LookPreset::label),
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
            EditorRow::BackdropBlur => self.backdrop_blur.label(),
            EditorRow::BackdropOpacity => backdrop_opacity_label(self.backdrop_opacity),
            EditorRow::BackdropFit => self.backdrop_fit.label(),
            EditorRow::AnimatedArtwork => animated_artwork_label(self.animated_artwork),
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
    pub fn swatch(&self, row: EditorRow) -> Option<Rgb> {
        match row {
            EditorRow::Accent => self.accent_override,
            EditorRow::Theme => self.base.palette.accent,
            _ => None,
        }
    }
}

/// Apply one of the curated backdrop kinds (`"art"`, `"gradient"`, `"solid"`).
pub fn set_draft_backdrop(theme: &mut Theme, kind: &str) {
    theme.background = match kind {
        "gradient" => gradient_for(theme),
        "solid" => Background::Solid,
        _ => Background::Art,
    };
}

/// Toggle a shelf on or off inside `shelves`, preserving canonical order.
pub fn toggle_shelf_in_list(shelves: &mut Vec<ShelfKind>, kind: ShelfKind) {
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
