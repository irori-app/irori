//! Curated 10-foot Appearance sheet over Home: 5 focused controls (`Layout`,
//! `Colour scheme`, `Accent colour`, `Background`, `Home shelves`) plus `Reset
//! to defaults` (and `Delete theme` only for genuine external user theme
//! files). Every setting saves directly to `UiPrefs` without cloning theme
//! files on disk.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnimationExt as _, AnyElement, App, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, rems,
};
use irori_ui::i18n::t;

use super::home::spring_scroll_y;
use super::overlay::step_index;
use super::row_helpers::{bp_dot, bp_trunc};
use super::tab_rail::bp_modal_surface;
use super::{BigPictureView, Colors, Overlay, PickerKind, Tab};
use crate::layout::{HomeLayout, Metrics, list_scroll};
use crate::theme::looks::LookPreset;
use crate::theme::store::{self, ThemeRef};
use crate::theme::{CoverShape, Rgb, ShelfKind, ThemeError, gallery};
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::backdrop_style::{BACKDROP_OPACITY_PRESETS, BackdropBlur};

/// Width of the editor sheet, in rem.
const SHEET_W: f32 = 30.0;
/// Height of a row, in rem.
const ROW_H: f32 = 3.0;
/// Height of the sheet's title, in rem.
const TITLE_H: f32 = 4.5;

mod draft;

pub(super) use draft::Editor;
use draft::toggle_shelf_in_list;
pub(in crate::view) use draft::{
    BACKDROP_KINDS, accent_from_hue, accent_options, apply_appearance_overrides,
};
pub(crate) use draft::{EditorRow, EditorSnapshot};

fn update_ui_prefs(cx: &App, f: impl FnOnce(&mut irori_core::settings::UiPrefs) + Send + 'static) {
    let b = irori_ui::backend(cx);
    irori_ui::state::run_infallible(
        cx,
        async move { b.settings.update_app(|app| f(&mut app.ui)) },
    )
    .detach();
}

fn notify_error(window: &mut Window, title: SharedString, e: &anyhow::Error, cx: &mut App) {
    if let Some(theme) = e.downcast_ref::<ThemeError>() {
        irori_ui::toast::Toast::error(theme.message().to_string())
            .title(title)
            .push(window, cx);
        return;
    }
    irori_ui::toast::notify_error(title, e, window, cx);
}

impl BigPictureView {
    /// Read genuine external user themes from disk, then apply overrides.
    pub(super) fn load_user_themes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let task = irori_ui::run(
            cx,
            async move { Ok(store::load(&store::themes_dir()).await) },
        );
        cx.spawn_in(window, async move |this, cx| {
            let themes = task.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.look.user = themes;
                this.look.loaded = true;
                this.look.resolve();
                this.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Open the Appearance editor over Home, starting from the current settings.
    pub(super) fn open_editor(&mut self, cx: &mut Context<Self>) {
        let base = self
            .look
            .find(&self.look.active)
            .unwrap_or_else(|| gallery::all()[0].theme.clone());
        let mut draft = apply_appearance_overrides(
            base.clone(),
            self.look.accent,
            self.look.backdrop.as_deref(),
            self.look.shelves.as_deref(),
        );
        if let Some(shape) = self.look.cover_shape {
            draft.covers.shape = shape;
        }
        self.look.editor = Some(Editor {
            base,
            draft,
            layout: self.look.layout,
            source: self.look.active.clone(),
            cover_shape_override: self.look.cover_shape,
            accent_override: self.look.accent,
            auto_accent: self.look.auto_accent,
            expand_focused_cover: self.look.expand_focused_cover,
            sound_pack: self.look.custom_sound_pack.clone(),
            backdrop_override: self.look.backdrop.clone(),
            backdrop_blur: self.look.backdrop_blur,
            backdrop_opacity: self.look.backdrop_opacity,
            animated_artwork: self.look.animated_artwork,
            shelves_override: self.look.shelves.clone(),
            ix: 0,
            history: Vec::new(),
            undone: Vec::new(),
        });
        self.overlay = None;
        self.page = None;
        self.set_tab(Tab::Home, cx);
        cx.notify();
    }

    pub(super) fn editor_input(
        &mut self,
        input: GamepadInput,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = &mut self.look.editor else {
            return;
        };
        let rows = editor.rows();
        let ix = editor.ix.min(rows.len().saturating_sub(1));
        if let Some(next) = step_index(ix, rows.len(), input) {
            editor.ix = next;
        } else {
            match input {
                GamepadInput::Alt
                    if rows.get(ix) == Some(&EditorRow::SoundPack)
                        && editor.sound_pack.is_some() =>
                {
                    self.clear_media_picker_target(
                        &super::file_picker::FilePickerTarget::SoundPack,
                        cx,
                    );
                    self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
                }
                GamepadInput::Confirm | GamepadInput::Alt => {
                    if let Some(&row) = rows.get(ix) {
                        self.activate_editor_row(row, cx);
                    }
                }
                GamepadInput::Back | GamepadInput::Menu => self.close_editor(cx),
                GamepadInput::PrevPage | GamepadInput::NextPage
                    if editor.swap_history(input == GamepadInput::NextPage) =>
                {
                    self.refresh(cx);
                }
                _ => {}
            }
        }
        cx.notify();
    }

    /// Live-preview a choice while browsing a visual picker without persisting
    /// side effects like navigation sounds yet.
    pub(crate) fn editor_preview_choice(
        &mut self,
        row: EditorRow,
        ix: usize,
        cx: &mut Context<Self>,
    ) {
        self.apply_editor_choice_inner(row, ix, false, cx);
    }

    /// Apply a discrete choice chosen inside `PickerKind::EditorChoice`.
    pub(crate) fn editor_apply_choice(
        &mut self,
        row: EditorRow,
        ix: usize,
        cx: &mut Context<Self>,
    ) {
        self.apply_editor_choice_inner(row, ix, true, cx);
    }

    /// Snapshot the current Appearance draft before a visual picker begins
    /// live-previewing choices.
    pub(crate) fn capture_visual_editor_snapshot(&mut self) {
        self.look.visual_picker_snapshot = self
            .look
            .editor
            .as_ref()
            .map(|ed| (ed.snapshot(), ed.history.len()));
    }

    /// Apply a continuous hue angle from the visual Accent picker's Hue bar.
    pub(crate) fn editor_apply_accent_hue(&mut self, hue_deg: u16, cx: &mut Context<Self>) {
        let rgb = accent_from_hue(hue_deg % 360);
        if let Some(ed) = &mut self.look.editor
            && (ed.auto_accent || ed.accent_override != Some(rgb))
        {
            ed.record(true, |s| {
                s.auto_accent = false;
                s.accent_override = Some(rgb);
            });
        }
        self.refresh(cx);
        cx.notify();
    }

    /// Apply a live opacity override from the visual Artwork Opacity slider.
    pub(crate) fn editor_apply_backdrop_opacity(
        &mut self,
        opacity: Option<u8>,
        cx: &mut Context<Self>,
    ) {
        let next = opacity.map(|p| p.min(100));
        if let Some(ed) = &mut self.look.editor
            && ed.backdrop_opacity != next
        {
            ed.record(false, |s| s.backdrop_opacity = next);
        }
        cx.notify();
    }

    /// Collapse all live-preview mutations made inside a visual picker into a
    /// single undo history entry on confirm.
    pub(crate) fn commit_visual_picker_history(&mut self) {
        let Some((snap, base_len)) = self.look.visual_picker_snapshot.take() else {
            return;
        };
        if let Some(ed) = &mut self.look.editor {
            ed.history.truncate(base_len);
            if ed.snapshot() != snap {
                ed.history.push(snap);
                ed.undone.clear();
            }
        }
    }

    /// Restore the pre-preview Appearance draft when a visual picker is
    /// cancelled with Back/Menu.
    pub(crate) fn cancel_visual_picker(&mut self, cx: &mut Context<Self>) {
        if let Some((snap, base_len)) = self.look.visual_picker_snapshot.take()
            && let Some(ed) = &mut self.look.editor
        {
            ed.history.truncate(base_len);
            ed.apply_snapshot(snap);
            self.refresh(cx);
            cx.notify();
        }
    }

    fn apply_editor_choice_inner(
        &mut self,
        row: EditorRow,
        ix: usize,
        commit_sounds: bool,
        cx: &mut Context<Self>,
    ) {
        if !row.is_picker() {
            return;
        }
        let theme_choice = (row == EditorRow::Theme).then(|| {
            let source = self.look.choices().get(ix).cloned()?;
            Some((source.clone(), self.look.find(&source)?))
        });
        if matches!(theme_choice, Some(None)) {
            return;
        }
        if let Some(ed) = &mut self.look.editor {
            match row {
                EditorRow::Looks => {
                    if let Some(&preset) = LookPreset::ALL.get(ix) {
                        let base = gallery::get(preset.theme_id)
                            .map(|b| b.theme.clone())
                            .unwrap_or_else(|| gallery::all()[0].theme.clone());
                        let src = ThemeRef::BuiltIn(preset.theme_id.into());
                        ed.record(true, |s| {
                            s.layout = preset.layout;
                            s.cover_shape_override = Some(preset.cover_shape);
                            s.source = src;
                            s.base = base;
                            s.accent_override = None;
                            s.auto_accent = preset.auto_accent;
                            s.expand_focused_cover = preset.expand_focused_cover;
                        });
                        if commit_sounds {
                            let nav = preset.nav_sounds;
                            let b = irori_ui::backend(cx);
                            irori_ui::state::run_infallible(cx, async move {
                                b.settings.update_app(|a| a.big_picture.sounds = nav);
                            })
                            .detach();
                        }
                    }
                }
                EditorRow::Layout => {
                    if let Some(&l) = HomeLayout::VISIBLE.get(ix)
                        && ed.layout != l
                    {
                        ed.record(false, |s| s.layout = l);
                    }
                }
                EditorRow::CoverShape => {
                    if let Some(&shape) = CoverShape::ALL.get(ix)
                        && ed.cover_shape_override != Some(shape)
                    {
                        ed.record(true, |s| s.cover_shape_override = Some(shape));
                    }
                }
                EditorRow::Theme => {
                    if let Some(Some((src, theme))) = theme_choice {
                        ed.set_scheme(src, theme);
                    }
                }
                EditorRow::Accent => {
                    if ix == 0 {
                        if !ed.auto_accent || ed.accent_override.is_some() {
                            ed.record(true, |s| {
                                s.auto_accent = true;
                                s.accent_override = None;
                            });
                        }
                    } else if let Some(&a) = accent_options().get(ix - 1)
                        && (ed.auto_accent || ed.accent_override != a)
                    {
                        ed.record(true, |s| {
                            s.auto_accent = false;
                            s.accent_override = a;
                        });
                    }
                }
                EditorRow::Backdrop => {
                    if let Some(&k) = BACKDROP_KINDS.get(ix) {
                        let next = Some(k.to_owned());
                        if ed.backdrop_override != next || ed.draft.background.kind() != k {
                            ed.record(true, |s| s.backdrop_override = next);
                        }
                    }
                }
                EditorRow::BackdropBlur => {
                    if let Some(&blur) = BackdropBlur::ALL.get(ix)
                        && ed.backdrop_blur != blur
                    {
                        ed.record(false, |s| s.backdrop_blur = blur);
                    }
                }
                EditorRow::BackdropOpacity => {
                    if let Some(&pct) = BACKDROP_OPACITY_PRESETS.get(ix)
                        && ed.backdrop_opacity != pct
                    {
                        ed.record(false, |s| s.backdrop_opacity = pct);
                    }
                }
                EditorRow::AnimatedArtwork => {
                    if let Some(mode) = irori_ui_bigpicture::animated_art::mode_at_index(ix)
                        && ed.animated_artwork != mode
                    {
                        ed.record(false, |s| s.animated_artwork = mode);
                    }
                }
                EditorRow::HomeShelves => {
                    if let Some(&k) = ShelfKind::PRIMARY.get(ix) {
                        ed.record(true, |s| {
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
        }
        self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
        self.refresh(cx);
        cx.notify();
    }

    fn activate_editor_row(&mut self, row: EditorRow, cx: &mut Context<Self>) {
        match row {
            r if r.is_picker() => self.open_picker(PickerKind::EditorChoice { row: r }, cx),
            EditorRow::ExpandCover => {
                if let Some(editor) = &mut self.look.editor {
                    editor.record(false, |s| s.expand_focused_cover = !s.expand_focused_cover);
                    self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
                }
            }
            EditorRow::SoundPack => {
                let start = self
                    .look
                    .editor
                    .as_ref()
                    .and_then(|e| e.sound_pack.as_deref())
                    .map(std::path::PathBuf::from)
                    .filter(|p| p.is_dir())
                    .unwrap_or_default();
                self.open_file_picker(
                    t("bigpicture.editor.sound_pack"),
                    start,
                    super::file_picker::FilePickerTarget::SoundPack,
                    cx,
                );
            }
            EditorRow::Reset => {
                if let Some(editor) = &mut self.look.editor
                    && editor.reset_to_defaults()
                {
                    self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
                    self.refresh(cx);
                }
            }
            EditorRow::Delete => {
                if let Some(Editor {
                    source: ThemeRef::User(id),
                    ..
                }) = &self.look.editor
                {
                    self.overlay = Some(Overlay::DeleteTheme {
                        id: id.clone(),
                        choice: 0,
                    });
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// Close the Appearance editor and save all settings directly to `UiPrefs`
    /// and `BigPicturePrefs`.
    pub(super) fn close_editor(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.look.editor.take() else {
            return;
        };
        self.look.active = editor.source.clone();
        self.look.layout = editor.layout;
        self.look.cover_shape = editor.cover_shape_override;
        self.look.accent = editor.accent_override;
        self.look.auto_accent = editor.auto_accent;
        self.look.expand_focused_cover = editor.expand_focused_cover;
        self.look.backdrop = editor.backdrop_override.clone();
        self.look.backdrop_blur = editor.backdrop_blur;
        self.look.backdrop_opacity = editor.backdrop_opacity;
        self.look.animated_artwork = editor.animated_artwork;
        self.look.shelves = editor.shelves_override.clone();
        self.look.resolve();

        let layout = editor.layout.id().to_owned();
        let theme_setting = editor.source.setting();
        let accent = editor.accent_override.map(Rgb::hex).unwrap_or_default();
        let backdrop = editor.backdrop_override.unwrap_or_default();
        let animated_artwork = editor.animated_artwork;
        let shelves = editor
            .shelves_override
            .map(|list| list.into_iter().map(|k| k.id().to_owned()).collect());
        let cover_shape = editor.cover_shape_override.map(|s| s.id().to_owned());
        let auto_accent = editor.auto_accent;
        let expand_cover = editor.expand_focused_cover;
        let backdrop_blur = editor.backdrop_blur.to_pref();
        let backdrop_opacity = editor.backdrop_opacity;
        let b = irori_ui::backend(cx);
        irori_ui::state::run_infallible(cx, async move {
            b.settings.update_app(|app| {
                app.ui.big_picture_layout = layout;
                app.ui.big_picture_theme = theme_setting;
                app.ui.big_picture_accent = accent;
                app.ui.big_picture_backdrop = backdrop;
                app.ui.animated_artwork = animated_artwork;
                app.ui.big_picture_shelves = shelves;
                app.big_picture.cover_shape = cover_shape;
                app.big_picture.auto_accent = auto_accent;
                app.big_picture.expand_focused_cover = expand_cover;
                app.big_picture.backdrop_blur = backdrop_blur;
                app.big_picture.backdrop_opacity = backdrop_opacity;
            });
        })
        .detach();
        self.refresh(cx);
        cx.notify();
    }

    /// Persist a newly selected Home layout immediately.
    pub(crate) fn set_home_layout(&mut self, layout: HomeLayout, cx: &mut Context<Self>) {
        self.look.layout = layout;
        update_ui_prefs(cx, move |ui| ui.big_picture_layout = layout.id().to_owned());
        self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
        cx.notify();
    }

    /// Delete an external user theme `id` (asked first, see
    /// `Overlay::DeleteTheme`) and fall back to Irori's own colour scheme.
    pub(super) fn delete_theme(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.look.user.retain(|u| u.id != id);
        let default = ThemeRef::BuiltIn(gallery::DEFAULT_ID.into());
        if let Some(editor) = &mut self.look.editor {
            editor.set_scheme(default.clone(), gallery::all()[0].theme.clone());
            editor.ix = 0;
        }
        if self.look.active == ThemeRef::User(id.clone()) {
            self.look.active = default.clone();
            self.look.resolve();
            update_ui_prefs(cx, move |ui| ui.big_picture_theme = default.setting());
        }
        let task = irori_ui::run(
            cx,
            async move { store::delete(&store::themes_dir(), &id).await },
        );
        cx.spawn_in(window, async move |_, cx| {
            if let Err(e) = task.await {
                let _ = cx.update(|window, cx| {
                    notify_error(window, t("bigpicture.theme.error.delete"), &e, cx)
                });
            }
        })
        .detach();
        self.refresh(cx);
        cx.notify();
    }

    pub(super) fn render_editor(
        &self,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let editor = self.look.editor.as_ref()?;
        let rows = editor.rows();
        let ix = editor.ix.min(rows.len().saturating_sub(1));
        let width = SHEET_W.min(m.width * 0.55);
        let list_h = m.height - m.top_bar - TITLE_H - 1.5;
        let scroll = list_scroll(ix, None, ROW_H, 0.0, list_h);
        let focused_overlay = self.overlay.is_none();
        let items: Vec<AnyElement> = rows
            .iter()
            .enumerate()
            .map(|(i, row)| self.editor_row(editor, *row, i, i == ix && focused_overlay, c, cx))
            .collect();
        Some(
            v_flex()
                .id("bp-editor")
                .role(Role::Dialog)
                .aria_label(t("bigpicture.editor.title"))
                .absolute()
                .top_0()
                .bottom_0()
                .right_0()
                .w(rems(width))
                .px_5()
                .pt(rems(m.top_bar))
                .bg(bp_modal_surface(c, 0.94, 0.94, cx))
                .border_l_1()
                .border_color(c.border)
                .shadow_lg()
                .child(
                    v_flex()
                        .h(rems(TITLE_H))
                        .justify_center()
                        .gap_1()
                        .child(
                            div()
                                .text_2xl()
                                .font_extrabold()
                                .child(t("bigpicture.editor.title")),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(c.muted_foreground)
                                .child(t("bigpicture.editor.subtitle")),
                        ),
                )
                .child(
                    div()
                        .id("bp-editor-rows")
                        .role(Role::Menu)
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .relative()
                        .overflow_hidden()
                        .child(spring_scroll_y(
                            "bp-editor-scroll",
                            scroll,
                            |v| -v,
                            v_flex().absolute().left_0().right_0().children(items),
                        )),
                )
                .with_animation(
                    "bp-editor-in",
                    gpui_kit::Animation::new(irori_ui::motion::STANDARD)
                        .with_easing(gpui_kit::ease_out_quint()),
                    move |el, t| el.right(rems(-width * (1.0 - t))),
                )
                .into_any_element(),
        )
    }

    fn editor_row(
        &self,
        editor: &Editor,
        row: EditorRow,
        i: usize,
        focused: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = row.label();
        let value = editor.value(row);
        let swatch = editor.swatch(row);
        let danger = row == EditorRow::Delete;
        let (fg, muted) = if focused {
            (c.background, c.background.opacity(0.82))
        } else {
            (
                if danger { c.danger } else { c.foreground },
                c.muted_foreground,
            )
        };
        let aria = match &value {
            Some(v) => SharedString::from(format!("{label}: {v}")),
            None => label.clone(),
        };
        let chevron = if row == EditorRow::HomeShelves {
            IconName::ChevronRight
        } else {
            IconName::ChevronDown
        };
        h_flex()
            .id(row.id())
            .role(Role::MenuItem)
            .aria_label(aria)
            .aria_selected(focused)
            .when(focused, |d| d.aria_active_descendant())
            .w_full()
            .h(rems(ROW_H))
            .px_3()
            .gap_3()
            .items_center()
            .rounded(c.radius_lg)
            .cursor_pointer()
            .text_base()
            .text_color(fg)
            .when(focused, |d| {
                d.bg(if danger { c.danger } else { c.foreground })
            })
            .when_some(row.icon(), |d, icon| d.child(Icon::new(icon)))
            .child(bp_trunc(label, fg))
            .when_some(value, |d, value| {
                d.child(
                    h_flex()
                        .flex_shrink_0()
                        .max_w(rems(14.))
                        .min_w_0()
                        .gap_1p5()
                        .items_center()
                        .text_color(muted)
                        .when_some(swatch, |d, rgb| {
                            d.child(
                                bp_dot(1.05, rgb.hsla())
                                    .border_1()
                                    .border_color(fg.opacity(0.5)),
                            )
                        })
                        .child(div().min_w_0().truncate().child(value))
                        .when(row.is_picker(), |d| d.child(Icon::new(chevron).xsmall())),
                )
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(editor) = &mut this.look.editor {
                    editor.ix = i;
                }
                this.activate_editor_row(row, cx);
                this.focus.focus(window, cx);
            }))
            .into_any_element()
    }
}
