//! What Big Picture looks like now: the colours it paints with (the
//! interface theme's, with a Big Picture theme's laid over them and held
//! legible), the theme and layout in use, the user's own themes, and the
//! editor's draft while it is open.

use irori_core::UiPrefs;
use irori_core::big_picture_prefs::BigPicturePrefs;
pub(crate) use irori_ui_bigpicture::Colors;

use super::editor::{Editor, apply_appearance_overrides};
use crate::layout::HomeLayout;
use crate::theme::store::{ThemeRef, UserTheme};
use crate::theme::{CoverShape, Rgb, ShelfKind, Theme, gallery};

/// The theme and layout in use, the user's own themes, and the editor.
pub(crate) struct Look {
    /// The layout setting.
    pub layout: HomeLayout,
    /// The colour scheme setting.
    pub active: ThemeRef,
    /// Optional accent colour override saved directly in `UiPrefs`.
    pub accent: Option<Rgb>,
    /// Optional background kind override (`"art"`, `"gradient"`, `"solid"`).
    pub backdrop: Option<String>,
    /// Optional enabled Home shelves saved directly in `UiPrefs`.
    pub shelves: Option<Vec<ShelfKind>>,
    /// Optional cover shape override saved in `BigPicturePrefs::cover_shape`.
    pub cover_shape: Option<CoverShape>,
    /// The active theme, resolved with overrides applied.
    pub theme: Theme,
    /// Genuine external `.irori-theme.json` themes read from disk.
    pub user: Vec<UserTheme>,
    pub loaded: bool,
    pub(super) editor: Option<Editor>,
}

fn parse_backdrop_setting(raw: &str) -> Option<String> {
    match raw.trim() {
        "art" | "gradient" | "solid" => Some(raw.trim().to_owned()),
        _ => None,
    }
}

fn parse_shelves_setting(raw: Option<&[String]>) -> Option<Vec<ShelfKind>> {
    let ids = raw?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        if let Some(kind) = ShelfKind::from_id(id)
            && !out.contains(&kind)
        {
            out.push(kind);
        }
    }
    Some(out)
}

impl Look {
    pub fn from_app(app: &irori_core::AppSettings) -> Self {
        let mut look = Self::new(&app.ui);
        look.follow_big_picture_prefs(&app.big_picture);
        look
    }

    pub fn new(ui: &UiPrefs) -> Self {
        let mut look = Self {
            layout: HomeLayout::default(),
            active: ThemeRef::BuiltIn(gallery::DEFAULT_ID.into()),
            accent: None,
            backdrop: None,
            shelves: None,
            cover_shape: None,
            theme: Theme::default(),
            user: Vec::new(),
            loaded: false,
            editor: None,
        };
        look.follow_settings(ui);
        look
    }

    /// The theme to draw: the editor's draft while it is open.
    pub fn theme(&self) -> &Theme {
        match &self.editor {
            Some(editor) => &editor.draft,
            None => &self.theme,
        }
    }

    /// The layout to draw: the editor's while it is open.
    pub fn layout(&self) -> HomeLayout {
        match &self.editor {
            Some(editor) => editor.layout,
            None => self.layout,
        }
    }

    /// Take up changed settings. Returns whether anything changed.
    pub fn follow_settings(&mut self, ui: &UiPrefs) -> bool {
        let layout = HomeLayout::from_setting(&ui.big_picture_layout);
        let active = ThemeRef::parse(&ui.big_picture_theme);
        let accent = Rgb::parse(&ui.big_picture_accent);
        let backdrop = parse_backdrop_setting(&ui.big_picture_backdrop);
        let shelves = parse_shelves_setting(ui.big_picture_shelves.as_deref());
        if layout == self.layout
            && active == self.active
            && accent == self.accent
            && backdrop == self.backdrop
            && shelves == self.shelves
        {
            return false;
        }
        self.layout = layout;
        self.active = active;
        self.accent = accent;
        self.backdrop = backdrop;
        self.shelves = shelves;
        self.resolve();
        true
    }

    /// Take up changed UI and Big Picture settings. Returns whether anything changed.
    pub fn follow_app(&mut self, app: &irori_core::AppSettings) -> bool {
        let a = self.follow_settings(&app.ui);
        let b = self.follow_big_picture_prefs(&app.big_picture);
        a || b
    }

    /// Take up changed `BigPicturePrefs` appearance overrides (cover shape).
    pub fn follow_big_picture_prefs(&mut self, bp: &BigPicturePrefs) -> bool {
        let shape = bp.cover_shape.as_deref().and_then(CoverShape::from_id);
        if shape == self.cover_shape {
            return false;
        }
        self.cover_shape = shape;
        self.resolve();
        true
    }

    /// Find the active colour scheme and layer direct `UiPrefs` overrides on
    /// top; falls back to Irori's own while user themes load or if missing.
    pub fn resolve(&mut self) {
        let base = self
            .find(&self.active)
            .unwrap_or_else(|| gallery::all()[0].theme.clone());
        let mut theme = apply_appearance_overrides(
            base,
            self.accent,
            self.backdrop.as_deref(),
            self.shelves.as_deref(),
        );
        if let Some(shape) = self.cover_shape {
            theme.covers.shape = shape;
        }
        self.theme = theme;
    }

    pub fn find(&self, r: &ThemeRef) -> Option<Theme> {
        match r {
            ThemeRef::BuiltIn(id) => gallery::get(id).map(|b| b.theme.clone()),
            ThemeRef::User(id) => self
                .user
                .iter()
                .find(|u| &u.id == id)
                .map(|u| u.theme.clone()),
        }
    }

    /// Every theme to choose from: the gallery, then the user's.
    pub fn choices(&self) -> Vec<ThemeRef> {
        gallery::all()
            .iter()
            .map(|b| ThemeRef::BuiltIn(b.id.into()))
            .chain(self.user.iter().map(|u| ThemeRef::User(u.id.clone())))
            .collect()
    }
}
