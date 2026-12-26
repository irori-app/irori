//! What Big Picture looks like now: the colours it paints with (the
//! interface theme's, with a Big Picture theme's laid over them and held
//! legible), the theme and layout in use, the user's own themes, and the
//! editor's draft while it is open.

use irori_core::UiPrefs;
use irori_core::big_picture_prefs::BigPicturePrefs;
use irori_core::settings::AnimatedArtworkMode;
pub(crate) use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::backdrop_style::BackdropBlur;

use super::editor::{Editor, EditorSnapshot, apply_appearance_overrides};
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
    /// Derive accent color from focused game's artwork (`BigPicturePrefs::auto_accent`).
    pub auto_accent: bool,
    /// Expand focused cover to wide aspect on Shelves (`BigPicturePrefs::expand_focused_cover`).
    pub expand_focused_cover: bool,
    /// Optional custom UI sound pack directory (`BigPicturePrefs::custom_sound_pack`).
    pub custom_sound_pack: Option<String>,
    /// Optional game-artwork backdrop blur mode (`BigPicturePrefs::backdrop_blur`).
    pub backdrop_blur: BackdropBlur,
    /// Optional game-artwork backdrop opacity percent (`BigPicturePrefs::backdrop_opacity`).
    pub backdrop_opacity: Option<u8>,
    /// Animated game artwork playback mode (`UiPrefs::animated_artwork`).
    pub animated_artwork: AnimatedArtworkMode,
    /// The active theme, resolved with overrides applied.
    pub theme: Theme,
    /// Genuine external `.irori-theme.json` themes read from disk.
    pub user: Vec<UserTheme>,
    pub loaded: bool,
    pub(super) editor: Option<Editor>,
    /// Undo snapshot captured when a visual appearance picker opens so Back
    /// restores the pre-preview draft cleanly.
    pub(super) visual_picker_snapshot: Option<(EditorSnapshot, usize)>,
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
            auto_accent: false,
            expand_focused_cover: false,
            custom_sound_pack: None,
            backdrop_blur: BackdropBlur::Auto,
            backdrop_opacity: None,
            animated_artwork: AnimatedArtworkMode::Off,
            theme: Theme::default(),
            user: Vec::new(),
            loaded: false,
            editor: None,
            visual_picker_snapshot: None,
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
        let animated = ui.animated_artwork;
        if layout == self.layout
            && active == self.active
            && accent == self.accent
            && backdrop == self.backdrop
            && shelves == self.shelves
            && animated == self.animated_artwork
        {
            return false;
        }
        self.layout = layout;
        self.active = active;
        self.accent = accent;
        self.backdrop = backdrop;
        self.shelves = shelves;
        self.animated_artwork = animated;
        self.resolve();
        true
    }

    /// Take up changed UI and Big Picture settings. Returns whether anything changed.
    pub fn follow_app(&mut self, app: &irori_core::AppSettings) -> bool {
        let a = self.follow_settings(&app.ui);
        let b = self.follow_big_picture_prefs(&app.big_picture);
        a || b
    }

    /// Whether dynamic artwork accent is currently active.
    pub fn auto_accent(&self) -> bool {
        match &self.editor {
            Some(editor) => editor.auto_accent,
            None => self.auto_accent,
        }
    }

    /// Whether `Expand focused cover` in Shelves is currently active.
    pub fn expand_focused_cover(&self) -> bool {
        match &self.editor {
            Some(editor) => editor.expand_focused_cover,
            None => self.expand_focused_cover,
        }
    }

    /// Active game-artwork backdrop blur mode (editor draft while open).
    pub fn backdrop_blur(&self) -> BackdropBlur {
        match &self.editor {
            Some(editor) => editor.backdrop_blur,
            None => self.backdrop_blur,
        }
    }

    /// Active game-artwork backdrop opacity override (editor draft while open).
    pub fn backdrop_opacity(&self) -> Option<u8> {
        match &self.editor {
            Some(editor) => editor.backdrop_opacity,
            None => self.backdrop_opacity,
        }
    }

    /// Take up changed `BigPicturePrefs` appearance overrides.
    pub fn follow_big_picture_prefs(&mut self, bp: &BigPicturePrefs) -> bool {
        let shape = bp.cover_shape.as_deref().and_then(CoverShape::from_id);
        let sound_pack = bp
            .custom_sound_pack
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let blur = BackdropBlur::from_pref(bp.backdrop_blur.as_deref());
        let opacity = bp.backdrop_opacity.map(|p| p.min(100));
        if shape == self.cover_shape
            && bp.auto_accent == self.auto_accent
            && bp.expand_focused_cover == self.expand_focused_cover
            && sound_pack == self.custom_sound_pack
            && blur == self.backdrop_blur
            && opacity == self.backdrop_opacity
        {
            return false;
        }
        self.cover_shape = shape;
        self.auto_accent = bp.auto_accent;
        self.expand_focused_cover = bp.expand_focused_cover;
        self.custom_sound_pack = sound_pack;
        self.backdrop_blur = blur;
        self.backdrop_opacity = opacity;
        self.resolve();
        true
    }

    /// Resolve frame colours, applying contrast-clamped auto-accent from
    /// `focused` artwork when enabled.
    pub fn resolved_colors(
        &self,
        focused: Option<&irori_core::GameInfo>,
        cx: &mut gpui_kit::App,
    ) -> Colors {
        let mut c = Colors::of(cx, self.theme());
        if self.auto_accent()
            && let Some(url) = focused
                .and_then(|g| g.hero_art().or_else(|| g.cover_art()))
                .map(str::to_owned)
            && let Some(amb) = irori_ui::art::ambient(&url, cx)
        {
            c = c.with_auto_accent(irori_ui::style::art_tint(amb.rgb, cx));
        }
        c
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
/// How [`super::BigPictureView::game_info`] draws a game's title block.
#[derive(Debug, Clone, Copy)]
pub(super) struct InfoStyle {
    /// Size of the title's text, in rem.
    pub(crate) title: f32,
    /// Height of the logo in its place, in rem; 0 for none.
    pub(crate) logo: f32,
    /// Lines of description; 0 for none.
    pub(crate) lines: usize,
    pub(crate) centered: bool,
    /// Widest the title may be, in rem.
    pub(crate) max_w: f32,
}

/// Normalize game logo height and max width for consistent perceived visual
/// area across stacked crests (~1.4:1), medium wordmarks (~2.6:1), and
/// ultra-wide banners (~5.0:1).
pub(super) fn logo_box_size(base_h: f32, max_w: f32, aspect: Option<f32>) -> (f32, f32) {
    let w_over_h = aspect
        .filter(|&a| a.is_finite() && a > 0.0)
        .map_or(2.6, |a| (1.0 / a).clamp(0.9, 6.0));
    let target_area = base_h * (base_h * 2.5);
    let h = (target_area / w_over_h)
        .sqrt()
        .clamp(base_h * 0.72, base_h * 1.38);
    let w = max_w.min(base_h * 3.8);
    (h, w)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logo_box_size_balances_compact_medium_and_wide_logos() {
        let base_h = 5.2;
        let (compact_h, compact_w) = logo_box_size(base_h, 40.0, Some(1.0 / 1.45));
        let (medium_h, _) = logo_box_size(base_h, 40.0, Some(1.0 / 2.8));
        let (wide_h, wide_w) = logo_box_size(base_h, 40.0, Some(1.0 / 5.0));
        assert!(compact_h > medium_h && medium_h > wide_h);
        assert!(compact_h > 6.5 && compact_h <= base_h * 1.38 + 1e-4);
        assert!(wide_h >= base_h * 0.72 - 1e-4 && wide_h < 4.0);
        assert!(wide_w <= base_h * 3.8 + 1e-4 && compact_w <= base_h * 3.8 + 1e-4);
        let (_, narrow_cap) = logo_box_size(base_h, 14.0, Some(1.0 / 5.0));
        assert_eq!(narrow_cap, 14.0);
    }
}
