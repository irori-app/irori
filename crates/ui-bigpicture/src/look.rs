//! Big Picture look state: active theme, layout, cover shape, pack overrides,
//! and resolved colors.

use irori_core::UiPrefs;
use irori_core::big_picture_prefs::BigPicturePrefs;
use irori_core::settings::AnimatedArtworkMode;

use crate::backdrop_style::BackdropBlur;
use crate::colors::Colors;
use crate::editor_draft::{Editor, EditorSnapshot, apply_appearance_overrides};
use crate::layout::HomeLayout;
use crate::pack_runtime::ActiveBpPack;
use crate::shelves::BpShelfSlot;
use crate::theme::store::{ThemeRef, UserTheme};
use crate::theme::{
    BpUserOverrides, CoverShape, CoverStyle, ResolvedFocusStyle, Rgb, ShelfKind, Theme, gallery,
};

/// The theme and layout in use, the user's own themes, and the editor.
pub struct Look {
    pub layout: HomeLayout,
    pub layout_explicit: bool,
    pub active: ThemeRef,
    pub accent: Option<Rgb>,
    pub backdrop: Option<String>,
    pub shelves: Option<Vec<ShelfKind>>,
    pub raw_shelves: Option<Vec<String>>,
    pub cover_shape: Option<CoverShape>,
    pub auto_accent: bool,
    pub expand_focused_cover: bool,
    pub custom_sound_pack: Option<String>,
    pub backdrop_blur: BackdropBlur,
    pub backdrop_opacity: Option<u8>,
    pub animated_artwork: AnimatedArtworkMode,
    pub theme: Theme,
    pub pack: Option<ActiveBpPack>,
    pub user: Vec<UserTheme>,
    pub loaded: bool,
    pub editor: Option<Editor>,
    pub visual_picker_snapshot: Option<(EditorSnapshot, usize)>,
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
            layout_explicit: false,
            active: ThemeRef::BuiltIn(gallery::DEFAULT_ID.into()),
            accent: None,
            backdrop: None,
            shelves: None,
            raw_shelves: None,
            cover_shape: None,
            auto_accent: false,
            expand_focused_cover: false,
            custom_sound_pack: None,
            backdrop_blur: BackdropBlur::Auto,
            backdrop_opacity: None,
            animated_artwork: AnimatedArtworkMode::Off,
            theme: Theme::default(),
            pack: None,
            user: Vec::new(),
            loaded: false,
            editor: None,
            visual_picker_snapshot: None,
        };
        look.follow_settings(ui);
        look
    }

    /// Live changes may call Editor::record. Keep both stacks out of reach
    /// until a confirmed change is committed as one undo step.
    pub fn edit_draft<T>(&mut self, edit: impl FnOnce(&mut Editor) -> T) -> Option<T> {
        let ed = self.editor.as_mut()?;
        if self.visual_picker_snapshot.is_none() {
            return Some(edit(ed));
        }
        let history = std::mem::take(&mut ed.history);
        let undone = std::mem::take(&mut ed.undone);
        let result = edit(ed);
        ed.history = history;
        ed.undone = undone;
        Some(result)
    }

    pub fn theme(&self) -> &Theme {
        self.editor.as_ref().map_or(&self.theme, |e| &e.draft)
    }

    pub fn layout(&self) -> HomeLayout {
        match &self.editor {
            Some(editor) => editor.layout,
            None if !self.layout_explicit => self
                .pack
                .as_ref()
                .map_or(self.layout, |p| p.resolved.layout),
            None => self.layout,
        }
    }

    pub fn effective_cover_style(&self) -> CoverStyle {
        if let Some(editor) = &self.editor {
            return editor.draft.covers;
        }
        self.pack
            .as_ref()
            .map_or(self.theme.covers, |p| p.resolved.covers.cover_style())
    }

    pub fn effective_focus_style(&self) -> ResolvedFocusStyle {
        self.pack
            .as_ref()
            .map_or_else(ResolvedFocusStyle::default, |p| p.resolved.focus)
    }

    pub fn effective_pack_shelves(&self) -> Option<&[BpShelfSlot]> {
        self.pack.as_ref().map(|p| p.resolved.shelves.as_slice())
    }

    pub fn follow_settings(&mut self, ui: &UiPrefs) -> bool {
        let layout_explicit = !ui.big_picture_layout.trim().is_empty();
        let layout = HomeLayout::from_setting(&ui.big_picture_layout);
        let active = ThemeRef::parse(&ui.big_picture_theme);
        let accent = Rgb::parse(&ui.big_picture_accent);
        let backdrop = parse_backdrop_setting(&ui.big_picture_backdrop);
        let shelves = parse_shelves_setting(ui.big_picture_shelves.as_deref());
        let raw_shelves = ui.big_picture_shelves.clone();
        let animated = ui.animated_artwork;
        if layout == self.layout
            && layout_explicit == self.layout_explicit
            && active == self.active
            && accent == self.accent
            && backdrop == self.backdrop
            && shelves == self.shelves
            && raw_shelves == self.raw_shelves
            && animated == self.animated_artwork
        {
            return false;
        }
        self.layout = layout;
        self.layout_explicit = layout_explicit;
        self.active = active;
        self.accent = accent;
        self.backdrop = backdrop;
        self.shelves = shelves;
        self.raw_shelves = raw_shelves;
        self.animated_artwork = animated;
        self.resolve();
        true
    }

    pub fn follow_app(&mut self, app: &irori_core::AppSettings) -> bool {
        let a = self.follow_settings(&app.ui);
        let b = self.follow_big_picture_prefs(&app.big_picture);
        a || b
    }

    pub fn auto_accent(&self) -> bool {
        self.editor
            .as_ref()
            .map_or(self.auto_accent, |e| e.auto_accent)
    }

    pub fn expand_focused_cover(&self) -> bool {
        match &self.editor {
            Some(editor) => editor.expand_focused_cover,
            None => {
                self.expand_focused_cover
                    || self
                        .pack
                        .as_ref()
                        .is_some_and(|p| p.resolved.covers.expand_focused_cover)
            }
        }
    }

    pub fn backdrop_blur(&self) -> BackdropBlur {
        match &self.editor {
            Some(editor) => editor.backdrop_blur,
            None if self.backdrop_blur != BackdropBlur::Auto => self.backdrop_blur,
            None => self
                .pack
                .as_ref()
                .map_or(self.backdrop_blur, |p| p.resolved.backdrop_blur),
        }
    }

    pub fn backdrop_opacity(&self) -> Option<u8> {
        match &self.editor {
            Some(editor) => editor.backdrop_opacity,
            None if self.backdrop_opacity.is_some() => self.backdrop_opacity,
            None => self.pack.as_ref().and_then(|p| p.resolved.backdrop_opacity),
        }
    }

    pub fn pack_overrides(&self) -> BpUserOverrides {
        BpUserOverrides {
            layout: self.layout_explicit.then_some(self.layout),
            accent: self.accent,
            cover_shape: self.cover_shape,
            expand_focused_cover: self.expand_focused_cover.then_some(true),
            auto_accent: None,
            launch_splash: None,
            startup_intro: None,
            shelves: self
                .raw_shelves
                .as_deref()
                .map(|raw| BpShelfSlot::parse_list(raw.iter().map(String::as_str))),
            backdrop_blur: (self.backdrop_blur != BackdropBlur::Auto).then_some(self.backdrop_blur),
            backdrop_opacity: self.backdrop_opacity,
        }
    }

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

    /// Bind the built-in identity to the resolved look, never to RGB values.
    /// A user theme named Hearth, a pack or an editor draft stays independent.
    pub fn is_hearth(&self) -> bool {
        self.pack.is_none()
            && self.editor.is_none()
            && matches!(&self.active, ThemeRef::BuiltIn(name) if name == "hearth")
    }

    pub fn resolved_colors(
        &self,
        focused: Option<&irori_core::GameInfo>,
        cx: &mut gpui_kit::App,
    ) -> Colors {
        if self.editor.is_none()
            && let Some(pack) = self.pack.as_ref()
            && let Some(colors) = pack.resolve_colors(&self.pack_overrides(), focused, cx)
        {
            return colors;
        }
        let mut c = Colors::of(cx, self.theme());
        c.hearth = self.is_hearth();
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

    /// Imported files are selected in the community pane, separate from
    /// the built-in colour schemes. All picker paths use this order.
    pub fn choices(&self) -> Vec<ThemeRef> {
        if self
            .editor
            .as_ref()
            .is_some_and(|ed| ed.pane == crate::editor_draft::EditorPane::Packs)
        {
            return self
                .user
                .iter()
                .map(|u| ThemeRef::User(u.id.clone()))
                .collect();
        }
        gallery::all()
            .iter()
            .map(|b| ThemeRef::BuiltIn(b.id.into()))
            .collect()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct InfoStyle {
    pub title: f32,
    pub logo: f32,
    pub lines: usize,
    pub centered: bool,
    pub max_w: f32,
}

pub fn logo_box_size(base_h: f32, max_w: f32, aspect: Option<f32>) -> (f32, f32) {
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
    fn hearth_treatment_is_exclusive_to_the_builtin() {
        let mut look = Look::new(&UiPrefs::default());
        assert!(!look.is_hearth());
        look.active = ThemeRef::BuiltIn("hearth".into());
        assert!(look.is_hearth());
        look.active = ThemeRef::User("hearth".into());
        assert!(!look.is_hearth());
    }
}
