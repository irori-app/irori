//! Curated 10-foot Appearance sheet over Home: 5 focused controls (`Layout`,
//! `Colour scheme`, `Accent colour`, `Background`, `Home shelves`) plus `Reset
//! to defaults` (and `Delete theme` only for genuine external user theme
//! files). Every setting saves directly to `UiPrefs` without cloning theme
//! files on disk.

use std::rc::Rc;

use gpui_kit::component::{StyledExt as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnimationExt as _, AnyElement, App, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, rems,
};
use irori_ui::i18n::t;

use super::home::spring_scroll_y;
use super::overlay::step_index;
use super::tab_rail::bp_modal_surface;
use super::{BigPictureView, Colors, Overlay, PickerKind, Tab};
use crate::layout::{HomeLayout, Metrics, list_scroll};
use crate::theme::store::{self, ThemeRef};
use crate::theme::{Rgb, ThemeError, gallery};
use irori_ui::gamepad::GamepadInput;

/// Width of the editor sheet, in rem.
const SHEET_W: f32 = 30.0;
/// Expanded width when browsing the embedded Big Picture Packs panel, in rem.
const PACKS_SHEET_W: f32 = 42.0;
/// Height of a row, in rem.
const ROW_H: f32 = 3.0;
/// Height of the sheet's title, in rem.
const TITLE_H: f32 = 4.5;

mod draft;

pub(in crate::view) use draft::{
    BACKDROP_KINDS, accent_from_hue, accent_options, apply_appearance_overrides,
};
pub(super) use draft::{Editor, EditorPane};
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
            pane: EditorPane::Settings,
            packs_ix: 0,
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.look.editor.as_ref().map(|e| e.pane) else {
            return;
        };
        if pane == EditorPane::Packs {
            self.packs_pane_input(input, window, cx);
            return;
        }
        let show_packs = self.packs.show_packs_tab(cx);
        let Some(editor) = &mut self.look.editor else {
            return;
        };
        let rows = editor.rows();
        let ix = editor.ix.min(rows.len().saturating_sub(1));
        if let Some(next) = step_index(ix, rows.len(), input) {
            editor.ix = next;
        } else {
            match input {
                GamepadInput::PrevTrigger | GamepadInput::NextTrigger if show_packs => {
                    editor.pane = EditorPane::Packs;
                    self.emit_cue(crate::nav_sound::Cue::Tab, cx);
                }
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
                GamepadInput::PrevPage | GamepadInput::NextPage
                    if show_packs && editor.history.is_empty() && editor.undone.is_empty() =>
                {
                    editor.pane = EditorPane::Packs;
                    self.emit_cue(crate::nav_sound::Cue::Tab, cx);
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
        if let Some(ed) = &mut self.look.editor
            && let Some(nav) = ed.apply_choice(row, ix, theme_choice.flatten())
            && commit_sounds
        {
            let b = irori_ui::backend(cx);
            irori_ui::state::run_infallible(cx, async move {
                b.settings.update_app(|a| a.big_picture.sounds = nav);
            })
            .detach();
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
        self.packs.bp_packs_panel = None;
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
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (pane, ix, rows) = {
            let editor = self.look.editor.as_ref()?;
            let rows = editor.rows();
            let ix = editor.ix.min(rows.len().saturating_sub(1));
            (editor.pane, ix, rows)
        };
        let show_packs_tab = self.packs.show_packs_tab(cx);
        let width = if pane == EditorPane::Packs {
            PACKS_SHEET_W.min(m.width * 0.72)
        } else {
            SHEET_W.min(m.width * 0.55)
        };
        let pane_bar_h = if show_packs_tab {
            irori_ui_bigpicture::pack_runtime::PANE_BAR_H
        } else {
            0.0
        };
        let list_h = m.height - m.top_bar - TITLE_H - pane_bar_h - 1.5;
        let body: AnyElement = match pane {
            EditorPane::Settings => {
                let scroll = list_scroll(ix, None, ROW_H, 0.0, list_h);
                let focused_overlay = self.overlay.is_none();
                let editor = self.look.editor.as_ref()?;
                let entity = cx.entity().downgrade();
                let items: Vec<AnyElement> = rows
                    .iter()
                    .enumerate()
                    .map(|(i, &row)| {
                        let weak = entity.clone();
                        let on_click: irori_ui_bigpicture::pack_runtime::RowActivateFn =
                            Rc::new(move |idx, window, cx| {
                                if let Err(e) = weak.update(cx, |this, cx| {
                                    if let Some(ed) = this.look.editor.as_mut() {
                                        ed.ix = idx;
                                    }
                                    this.activate_editor_row(row, cx);
                                    this.focus.focus(window, cx);
                                }) {
                                    tracing::debug!(
                                        "BigPictureView dropped before editor row click: {e:#}"
                                    );
                                }
                            });
                        irori_ui_bigpicture::pack_runtime::render_editor_row(
                            editor,
                            row,
                            i,
                            i == ix && focused_overlay,
                            ROW_H,
                            c,
                            on_click,
                        )
                    })
                    .collect();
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
                    ))
                    .into_any_element()
            }
            EditorPane::Packs => {
                let opts = irori_ui_bigpicture::pack_runtime::PacksPaneOpts {
                    ix: self.look.editor.as_ref().map_or(0, |e| e.packs_ix),
                    focused_overlay: self.overlay.is_none(),
                    compact: m.compact,
                };
                let entity = cx.entity().downgrade();
                let on_activate: irori_ui_bigpicture::pack_runtime::RowActivateFn =
                    Rc::new(move |i, window, cx| {
                        if let Err(e) = entity.update(cx, |this, cx| {
                            if let Some(ed) = this.look.editor.as_mut() {
                                ed.packs_ix = i;
                            }
                            if this.packs.activate_row(i, 1, cx) {
                                this.sync_packs_runtime(window, cx);
                                this.emit_cue(crate::nav_sound::Cue::Toggle, cx);
                            }
                            this.focus.focus(window, cx);
                            cx.notify();
                        }) {
                            tracing::debug!("BigPictureView dropped before pack row click: {e:#}");
                        }
                    });
                irori_ui_bigpicture::pack_runtime::render_bp_packs_pane(
                    &mut self.packs,
                    opts,
                    c,
                    on_activate,
                    window,
                    cx,
                )
            }
        };
        let pane_switcher = show_packs_tab.then(|| self.render_editor_pane_tabs(pane, c, cx));
        let sheet = v_flex()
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
            .pb(rems(m.hints))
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
            .when_some(pane_switcher, |col, tabs| col.child(tabs))
            .child(body);
        if irori_ui::style::reduce_motion(cx) {
            Some(sheet.into_any_element())
        } else {
            Some(
                sheet
                    .with_animation(
                        "bp-editor-in",
                        gpui_kit::Animation::new(irori_ui::motion::STANDARD)
                            .with_easing(gpui_kit::ease_out_quint()),
                        move |el, t| el.right(rems(-width * (1.0 - t))),
                    )
                    .into_any_element(),
            )
        }
    }

    fn render_editor_pane_tabs(
        &self,
        active: EditorPane,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entity = cx.entity().downgrade();
        let on_select: irori_ui_bigpicture::pack_runtime::PaneSelectFn =
            Rc::new(move |is_packs, window, cx| {
                if let Err(e) = entity.update(cx, |this, cx| {
                    if let Some(ed) = this.look.editor.as_mut() {
                        ed.pane = if is_packs {
                            EditorPane::Packs
                        } else {
                            EditorPane::Settings
                        };
                    }
                    this.emit_cue(crate::nav_sound::Cue::Tab, cx);
                    this.focus.focus(window, cx);
                    cx.notify();
                }) {
                    tracing::debug!("BigPictureView dropped before pane tab click: {e:#}");
                }
            });
        irori_ui_bigpicture::pack_runtime::render_editor_pane_tabs(
            active == EditorPane::Packs,
            c,
            on_select,
            cx,
        )
    }

    fn packs_pane_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use irori_ui_bigpicture::pack_runtime::PacksPaneAction;
        let mut ix = self.look.editor.as_ref().map_or(0, |e| e.packs_ix);
        let action = self.packs.handle_pane_input(&mut ix, input, cx);
        if let Some(ed) = self.look.editor.as_mut() {
            ed.packs_ix = ix;
        }
        match action {
            PacksPaneAction::Activated => {
                self.sync_packs_runtime(window, cx);
                self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
            }
            PacksPaneAction::SwitchToSettings => {
                if let Some(ed) = self.look.editor.as_mut() {
                    ed.pane = EditorPane::Settings;
                }
                self.emit_cue(crate::nav_sound::Cue::Tab, cx);
            }
            PacksPaneAction::Close => self.close_editor(cx),
            PacksPaneAction::Moved | PacksPaneAction::Ignored => {}
        }
        cx.notify();
    }
}
