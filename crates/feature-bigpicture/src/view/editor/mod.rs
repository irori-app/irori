//! Curated 10-foot Appearance sheet over Home: 5 focused controls (`Layout`,
//! `Colour scheme`, `Accent colour`, `Background`, `Home shelves`) plus `Reset
//! to defaults` (and `Delete theme` only for genuine external user theme
//! files). Every setting saves directly to `UiPrefs` without cloning theme
//! files on disk.

use anyhow::Result;
use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnimationExt as _, AnyElement, App, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Task,
    Window, div, rems,
};
use irori_ui::i18n::{t, t_args};

use super::home::spring_scroll_y;
use super::overlay::step_index;
use super::picker::PickerKind;
use super::row_helpers::{bp_dot, bp_trunc};
use super::tab_rail::bp_modal_surface;
use super::{BigPictureView, Colors, Overlay, Tab};
use crate::gamepad::GamepadInput;
use crate::layout::{HomeLayout, Metrics, list_scroll};
use crate::theme::store::{self, ThemeRef};
use crate::theme::{Rgb, ShelfKind, Theme, ThemeError, gallery};

/// Width of the editor sheet, in rem.
const SHEET_W: f32 = 30.0;
/// Height of a row, in rem.
const ROW_H: f32 = 3.0;
/// Height of the sheet's title, in rem.
const TITLE_H: f32 = 4.5;

mod draft;

pub(crate) use draft::EditorRow;
use draft::toggle_shelf_in_list;
pub(in crate::view) use draft::{BACKDROP_KINDS, accent_options, apply_appearance_overrides};

#[derive(Clone, PartialEq)]
pub(crate) struct EditorSnapshot {
    source: ThemeRef,
    base: Theme,
    layout: HomeLayout,
    accent: Option<Rgb>,
    backdrop: Option<String>,
    shelves: Option<Vec<ShelfKind>>,
}

/// The Appearance editor's live state while open over Home.
pub(super) struct Editor {
    pub(crate) base: Theme,
    pub(crate) draft: Theme,
    pub(crate) layout: HomeLayout,
    pub(crate) source: ThemeRef,
    pub(crate) accent_override: Option<Rgb>,
    pub(crate) backdrop_override: Option<String>,
    pub(crate) shelves_override: Option<Vec<ShelfKind>>,
    pub(crate) ix: usize,
    pub(crate) history: Vec<EditorSnapshot>,
    pub(crate) undone: Vec<EditorSnapshot>,
}

/// Changes the editor can undo.
const UNDO_STEPS: usize = 100;

impl Editor {
    /// Focused rows: 5 settings + Reset to defaults (+ Delete for external
    /// user theme files).
    pub(crate) fn rows(&self) -> Vec<EditorRow> {
        let mut rows = vec![
            EditorRow::Layout,
            EditorRow::Theme,
            EditorRow::Accent,
            EditorRow::Backdrop,
            EditorRow::HomeShelves,
            EditorRow::Reset,
        ];
        if matches!(self.source, ThemeRef::User(_)) {
            rows.push(EditorRow::Delete);
        }
        rows
    }

    fn snapshot(&self) -> EditorSnapshot {
        EditorSnapshot {
            source: self.source.clone(),
            base: self.base.clone(),
            layout: self.layout,
            accent: self.accent_override,
            backdrop: self.backdrop_override.clone(),
            shelves: self.shelves_override.clone(),
        }
    }

    fn apply_snapshot(&mut self, snap: EditorSnapshot) {
        self.source = snap.source;
        self.base = snap.base;
        self.layout = snap.layout;
        self.accent_override = snap.accent;
        self.backdrop_override = snap.backdrop;
        self.shelves_override = snap.shelves;
        self.rebuild_draft();
    }

    fn rebuild_draft(&mut self) {
        self.draft = apply_appearance_overrides(
            self.base.clone(),
            self.accent_override,
            self.backdrop_override.as_deref(),
            self.shelves_override.as_deref(),
        );
    }

    fn record(&mut self, rebuild: bool, f: impl FnOnce(&mut Self)) -> bool {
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

    fn set_scheme(&mut self, source: ThemeRef, base: Theme) -> bool {
        if self.source == source && self.accent_override.is_none() {
            return false;
        }
        self.record(true, |s| {
            s.source = source;
            s.base = base;
            s.accent_override = None;
        })
    }

    fn reset_to_defaults(&mut self) -> bool {
        let default_ref = ThemeRef::BuiltIn(gallery::DEFAULT_ID.into());
        if self.layout == HomeLayout::default()
            && self.source == default_ref
            && self.accent_override.is_none()
            && self.backdrop_override.is_none()
            && self.shelves_override.is_none()
        {
            return false;
        }
        self.record(true, |s| {
            s.layout = HomeLayout::default();
            s.source = default_ref;
            s.base = gallery::all()[0].theme.clone();
            s.accent_override = None;
            s.backdrop_override = None;
            s.shelves_override = None;
        })
    }

    fn swap_history(&mut self, forward: bool) -> bool {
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
    fn value(&self, row: EditorRow) -> Option<SharedString> {
        let theme = &self.draft;
        Some(match row {
            EditorRow::Layout => self.layout.label(),
            EditorRow::Theme => match &self.source {
                ThemeRef::BuiltIn(id) if id == gallery::DEFAULT_ID => {
                    t("bigpicture.editor.scheme_follow_app")
                }
                _ => self.base.name.clone().into(),
            },
            EditorRow::Accent => match self.accent_override {
                Some(c) => SharedString::from(c.hex()),
                None => t("bigpicture.editor.color_default"),
            },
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
            EditorRow::Reset | EditorRow::Delete => return None,
        })
    }

    /// The colour a row shows as a swatch.
    fn swatch(&self, row: EditorRow) -> Option<Rgb> {
        match row {
            EditorRow::Accent => self.accent_override,
            EditorRow::Theme => self.base.palette.accent,
            _ => None,
        }
    }
}

/// Run blocking file work on the backend's blocking pool.
fn blocking<T: Send + 'static>(
    cx: &App,
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Task<Result<T>> {
    let handle = irori_ui::backend(cx).spawn_blocking(f);
    cx.background_executor().spawn(async move {
        handle
            .await
            .map_err(|e| anyhow::anyhow!("task failed: {e}"))?
    })
}

fn update_ui_prefs(cx: &App, f: impl FnOnce(&mut irori_core::settings::UiPrefs) + Send + 'static) {
    let b = irori_ui::backend(cx);
    irori_ui::state::run_infallible(
        cx,
        async move { b.settings.update_app(|app| f(&mut app.ui)) },
    )
    .detach();
}

fn notify_error(window: &mut Window, title: SharedString, e: &anyhow::Error, cx: &mut App) {
    let text = match e.downcast_ref::<ThemeError>() {
        Some(theme) => theme.message().to_string(),
        None => format!("{e:#}"),
    };
    window.push_notification(Notification::error(text).title(title), cx);
}

impl BigPictureView {
    /// Read genuine external user themes from disk, then apply overrides.
    pub(super) fn load_user_themes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let task = blocking(cx, || Ok(store::load(&store::themes_dir())));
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
    pub(super) fn open_editor(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let base = self
            .look
            .find(&self.look.active)
            .unwrap_or_else(|| gallery::all()[0].theme.clone());
        let draft = apply_appearance_overrides(
            base.clone(),
            self.look.accent,
            self.look.backdrop.as_deref(),
            self.look.shelves.as_deref(),
        );
        self.look.editor = Some(Editor {
            base,
            draft,
            layout: self.look.layout,
            source: self.look.active.clone(),
            accent_override: self.look.accent,
            backdrop_override: self.look.backdrop.clone(),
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

    /// Apply a discrete choice chosen inside `PickerKind::EditorChoice`.
    pub(crate) fn editor_apply_choice(
        &mut self,
        row: EditorRow,
        ix: usize,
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
                EditorRow::Layout => {
                    if let Some(&l) = HomeLayout::VISIBLE.get(ix)
                        && ed.layout != l
                    {
                        ed.record(false, |s| s.layout = l);
                    }
                }
                EditorRow::Theme => {
                    if let Some(Some((src, theme))) = theme_choice {
                        ed.set_scheme(src, theme);
                    }
                }
                EditorRow::Accent => {
                    if let Some(&a) = accent_options().get(ix)
                        && ed.accent_override != a
                    {
                        ed.record(true, |s| s.accent_override = a);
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
                EditorRow::Reset | EditorRow::Delete => {}
            }
        }
        self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
        self.refresh(cx);
        cx.notify();
    }

    fn activate_editor_row(&mut self, row: EditorRow, cx: &mut Context<Self>) {
        match row {
            r if r.is_picker() => self.open_picker(PickerKind::EditorChoice { row: r }, cx),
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

    /// Close the Appearance editor and save all settings directly to `UiPrefs`.
    pub(super) fn close_editor(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.look.editor.take() else {
            return;
        };
        self.look.active = editor.source.clone();
        self.look.layout = editor.layout;
        self.look.accent = editor.accent_override;
        self.look.backdrop = editor.backdrop_override.clone();
        self.look.shelves = editor.shelves_override.clone();
        self.look.resolve();

        let layout = editor.layout.id().to_owned();
        let theme_setting = editor.source.setting();
        let accent = editor.accent_override.map(Rgb::hex).unwrap_or_default();
        let backdrop = editor.backdrop_override.unwrap_or_default();
        let shelves = editor
            .shelves_override
            .map(|list| list.into_iter().map(|k| k.id().to_owned()).collect());
        update_ui_prefs(cx, move |ui| {
            ui.big_picture_layout = layout;
            ui.big_picture_theme = theme_setting;
            ui.big_picture_accent = accent;
            ui.big_picture_backdrop = backdrop;
            ui.big_picture_shelves = shelves;
        });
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
        let task = blocking(cx, move || store::delete(&store::themes_dir(), &id));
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
