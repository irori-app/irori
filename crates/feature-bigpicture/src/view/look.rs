//! What Big Picture looks like now: the colours it paints with (the
//! interface theme's, with a Big Picture theme's laid over them and held
//! legible), the theme and layout in use, the user's own themes, and the
//! editor's draft while it is open.

use irori_core::UiPrefs;
use irori_core::big_picture_prefs::BigPicturePrefs;
use irori_core::settings::AnimatedArtworkMode;
pub(crate) use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::backdrop_style::BackdropBlur;
use irori_ui_bigpicture::pack_runtime::{
    ActiveBpPack, HomeRowsInput, PackSyncAction, load_bp_pack_assets,
    read_cached_extension_shelves, sync_home_rows,
};
use irori_ui_bigpicture::{BpShelfSlot, BpUserOverrides, ResolvedFocusStyle};

use super::editor::{Editor, EditorSnapshot, apply_appearance_overrides};
use crate::layout::HomeLayout;
use crate::theme::store::{ThemeRef, UserTheme};
use crate::theme::{CoverShape, CoverStyle, Rgb, ShelfKind, Theme, gallery};

/// The theme and layout in use, the user's own themes, and the editor.
pub(crate) struct Look {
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
    pub(super) editor: Option<Editor>,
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

    pub fn choices(&self) -> Vec<ThemeRef> {
        gallery::all()
            .iter()
            .map(|b| ThemeRef::BuiltIn(b.id.into()))
            .chain(self.user.iter().map(|u| ThemeRef::User(u.id.clone())))
            .collect()
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct InfoStyle {
    pub(crate) title: f32,
    pub(crate) logo: f32,
    pub(crate) lines: usize,
    pub(crate) centered: bool,
    pub(crate) max_w: f32,
}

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

impl super::BigPictureView {
    pub(super) fn refresh_home_rows(
        &mut self,
        snapshot: &irori_services::LibrarySnapshot,
        user: &irori_services::UserData,
        categories: &std::sync::Arc<irori_services::CategoryIndex>,
        max_recent: u32,
        cx: &gpui_kit::App,
    ) {
        let previous = self.grid.focused(&self.lens()).and_then(|(r, c)| {
            Some((
                self.rows.get(r)?.kind.clone(),
                self.rows.get(r)?.games.get(c)?.id(),
            ))
        });
        let input = HomeRowsInput {
            snapshot,
            user,
            categories,
            max_recent,
            native_shelves: &self.look.theme().shelves,
            pack_shelves: self.look.effective_pack_shelves(),
            raw_shelves: self.look.raw_shelves.as_deref(),
            ext_shelves: &self.packs.ext_shelves,
        };
        if sync_home_rows(&mut self.rows, &mut self.rows_key, input, cx) {
            let lens = self.lens();
            self.grid.clamp(&lens);
            if let Some((kind, id)) = previous
                && let Some(row) = self.rows.iter().position(|r| r.kind == kind)
                && let Some(col) = self.rows[row].games.iter().position(|g| g.id() == id)
            {
                self.grid.set(row, col, &lens);
            }
            if self.home_search.row_id.is_some() {
                self.sync_home_search(cx);
            }
        }
    }

    pub(super) fn sync_extension_shelves(&mut self, cx: &mut gpui_kit::Context<Self>) {
        let next = read_cached_extension_shelves(cx);
        if next != self.packs.ext_shelves {
            self.packs.ext_shelves = next;
            self.refresh(cx);
        }
    }

    pub(super) fn sync_packs_runtime(
        &mut self,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        match self.packs.prepare_sync(window, cx) {
            PackSyncAction::Unchanged => {}
            PackSyncAction::Suppressed => {
                self.packs.teardown(cx);
                self.look.pack = None;
                self.refresh(cx);
            }
            PackSyncAction::Load { generation } => {
                let backend = irori_ui::backend(cx);
                let packs_root = irori_core::Paths::get().data.join("packs");
                let lang = irori_ui::i18n::language();
                let slots = irori_ui::models(cx)
                    .settings
                    .read(cx)
                    .app
                    .ui
                    .pack_slots
                    .clone();
                let task = irori_ui::run(cx, async move {
                    load_bp_pack_assets(packs_root, lang, slots, backend).await
                });
                cx.spawn_in(window, async move |this, cx| {
                    let Ok(assets) = task.await else {
                        return;
                    };
                    if let Err(e) = this.update(cx, |this, cx| {
                        if this.packs.load_gen != generation {
                            return;
                        }
                        let overrides = this.look.pack_overrides();
                        this.look.pack = this.packs.apply_loaded(assets, &overrides, cx);
                        this.refresh(cx);
                        cx.notify();
                    }) {
                        tracing::debug!("BigPictureView dropped before pack assets applied: {e:#}");
                    }
                })
                .detach();
            }
        }
    }
}

#[cfg(test)]
#[path = "look_tests.rs"]
mod tests;
