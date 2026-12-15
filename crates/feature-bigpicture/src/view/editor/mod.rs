//! Curated 10-foot Theme Editor sheet over Home: 4 visual selectors (`Theme`,
//! `Layout`, `Accent`, `Backdrop`) that open the centered `Overlay::Picker`
//! modal on `Confirm` / click, plus `Home shelves` toggles. `Left` / `Right`
//! never mutate values inline.

use anyhow::Result;
use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnimationExt as _, AnyElement, App, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, SpringAnimation, StatefulInteractiveElement as _,
    Styled as _, Task, Window, div, rems,
};
use irori_ui::i18n::{t, t_args};

use super::home::SCROLL_SPRING;
use super::picker::PickerKind;
use super::{BigPictureView, Colors, Overlay, Tab};
use crate::gamepad::GamepadInput;
use crate::layout::{HomeLayout, Metrics, list_scroll};
use crate::theme::store::{self, ThemeRef};
use crate::theme::{MAX_NAME, Rgb, ShelfKind, Theme, ThemeError, gallery};

/// Width of the editor sheet, in rem.
const SHEET_W: f32 = 30.0;
/// Height of a row, in rem.
const ROW_H: f32 = 3.0;
/// Height of the sheet's title, in rem.
const TITLE_H: f32 = 4.5;

mod draft;

pub(crate) use draft::EditorRow;
pub(in crate::view) use draft::{BACKDROP_KINDS, accent_options};
use draft::{set_draft_accent, set_draft_backdrop, toggle_draft_shelf};

/// The editor's state: the draft, where it came from, and the focused row.
pub(super) struct Editor {
    pub(crate) draft: Theme,
    pub(crate) layout: HomeLayout,
    /// The theme the draft started from, and that theme as it was.
    pub(crate) source: ThemeRef,
    pub(crate) original: Theme,
    pub(crate) ix: usize,
    /// The draft before each change, newest last, and the changes undone.
    pub(crate) history: Vec<(Theme, HomeLayout)>,
    pub(crate) undone: Vec<(Theme, HomeLayout)>,
}

/// Changes the editor can undo.
const UNDO_STEPS: usize = 100;

impl Editor {
    /// Curated rows: 4 visual selectors + Home shelves toggles (+ Delete for
    /// pre-existing user theme files).
    pub(crate) fn rows(&self) -> Vec<EditorRow> {
        let mut rows = vec![
            EditorRow::Theme,
            EditorRow::Layout,
            EditorRow::Accent,
            EditorRow::Backdrop,
        ];
        rows.extend(ShelfKind::ALL.map(EditorRow::Shelf));
        if matches!(self.source, ThemeRef::User(_)) {
            rows.push(EditorRow::Delete);
        }
        rows
    }

    /// Start over from `theme`, `source` of it.
    pub(in crate::view) fn load(&mut self, source: ThemeRef, theme: Theme) {
        if let Some(layout) = theme.layout {
            self.layout = match layout {
                HomeLayout::Spotlight | HomeLayout::Carousel => HomeLayout::Cinema,
                other => other,
            };
        }
        self.source = source;
        self.original = theme.clone();
        self.draft = theme;
        self.history.clear();
        self.undone.clear();
    }

    fn push_undo(&mut self, before: (Theme, HomeLayout)) {
        self.history.push(before);
        if self.history.len() > UNDO_STEPS {
            self.history.remove(0);
        }
        self.undone.clear();
    }

    pub(in crate::view) fn set_layout(&mut self, layout: HomeLayout) -> bool {
        if self.layout == layout {
            return false;
        }
        let before = (self.draft.clone(), self.layout);
        self.layout = layout;
        self.push_undo(before);
        true
    }

    pub(in crate::view) fn set_accent(&mut self, accent: Option<Rgb>) -> bool {
        let before = (self.draft.clone(), self.layout);
        set_draft_accent(&mut self.draft, accent);
        if (self.draft.clone(), self.layout) != before {
            self.push_undo(before);
            true
        } else {
            false
        }
    }

    pub(in crate::view) fn set_backdrop(&mut self, kind: &str) -> bool {
        let before = (self.draft.clone(), self.layout);
        set_draft_backdrop(&mut self.draft, kind);
        if (self.draft.clone(), self.layout) != before {
            self.push_undo(before);
            true
        } else {
            false
        }
    }

    pub(in crate::view) fn toggle_shelf(&mut self, kind: ShelfKind) -> bool {
        let before = (self.draft.clone(), self.layout);
        toggle_draft_shelf(&mut self.draft, kind);
        if (self.draft.clone(), self.layout) != before {
            self.push_undo(before);
            true
        } else {
            false
        }
    }

    /// Take back the last change. Returns whether there was one.
    pub(crate) fn undo(&mut self) -> bool {
        let Some(previous) = self.history.pop() else {
            return false;
        };
        let current = std::mem::replace(&mut self.draft, previous.0);
        self.undone.push((current, self.layout));
        self.layout = previous.1;
        true
    }

    /// Make the last change taken back again. Returns whether there was one.
    pub(crate) fn redo(&mut self) -> bool {
        let Some(next) = self.undone.pop() else {
            return false;
        };
        let current = std::mem::replace(&mut self.draft, next.0);
        self.history.push((current, self.layout));
        self.layout = next.1;
        true
    }

    /// The text of `row`'s value.
    fn value(&self, row: EditorRow) -> Option<SharedString> {
        let theme = &self.draft;
        Some(match row {
            EditorRow::Theme => theme.name.clone().into(),
            EditorRow::Layout => self.layout.label(),
            EditorRow::Accent => match theme.palette.accent {
                Some(c) => SharedString::from(c.hex()),
                None => t("bigpicture.editor.color_default"),
            },
            EditorRow::Backdrop => theme.background.label(),
            EditorRow::Shelf(kind) => {
                if theme.shelves.contains(&kind) {
                    t("bigpicture.toggle.on")
                } else {
                    t("bigpicture.toggle.off")
                }
            }
            EditorRow::Delete => return None,
        })
    }

    /// The colour a row shows as a swatch.
    fn swatch(&self, row: EditorRow) -> Option<Rgb> {
        match row {
            EditorRow::Accent => self.draft.palette.accent,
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

fn notify_error(window: &mut Window, title: SharedString, e: &anyhow::Error, cx: &mut App) {
    let text = match e.downcast_ref::<ThemeError>() {
        Some(theme) => theme.message().to_string(),
        None => format!("{e:#}"),
    };
    window.push_notification(Notification::error(text).title(title), cx);
}

impl BigPictureView {
    /// Read the user's themes from disk, then use the one the settings name.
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

    /// Open the editor over Home, starting from the theme in use.
    pub(super) fn open_editor(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let theme = self.look.theme.clone();
        self.look.editor = Some(Editor {
            layout: self.look.layout,
            source: self.look.active.clone(),
            original: theme.clone(),
            draft: theme,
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
        let last = rows.len().saturating_sub(1);
        let ix = editor.ix.min(last);
        match input {
            GamepadInput::Up => editor.ix = ix.saturating_sub(1),
            GamepadInput::Down => editor.ix = (ix + 1).min(last),
            GamepadInput::Confirm | GamepadInput::Alt => {
                if let Some(&row) = rows.get(ix) {
                    self.activate_editor_row(row, cx);
                }
            }
            GamepadInput::Back | GamepadInput::Menu => self.close_editor(cx),
            GamepadInput::PrevPage | GamepadInput::NextPage => {
                let done = if input == GamepadInput::PrevPage {
                    editor.undo()
                } else {
                    editor.redo()
                };
                if done {
                    self.refresh(cx);
                }
            }
            _ => {}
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
        match row {
            EditorRow::Theme => {
                let choices = self.look.choices();
                let Some(source) = choices.get(ix).cloned() else {
                    return;
                };
                if let Some(theme) = self.look.find(&source)
                    && let Some(editor) = &mut self.look.editor
                {
                    editor.load(source, theme);
                }
            }
            EditorRow::Layout => {
                if let Some(&layout) = HomeLayout::VISIBLE.get(ix)
                    && let Some(editor) = &mut self.look.editor
                {
                    editor.set_layout(layout);
                }
            }
            EditorRow::Accent => {
                let accents = accent_options();
                if let Some(&accent) = accents.get(ix)
                    && let Some(editor) = &mut self.look.editor
                {
                    editor.set_accent(accent);
                }
            }
            EditorRow::Backdrop => {
                if let Some(&kind) = BACKDROP_KINDS.get(ix)
                    && let Some(editor) = &mut self.look.editor
                {
                    editor.set_backdrop(kind);
                }
            }
            EditorRow::Shelf(_) | EditorRow::Delete => return,
        }
        self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
        self.refresh(cx);
        cx.notify();
    }

    fn activate_editor_row(&mut self, row: EditorRow, cx: &mut Context<Self>) {
        match row {
            EditorRow::Theme | EditorRow::Layout | EditorRow::Accent | EditorRow::Backdrop => {
                self.open_picker(PickerKind::EditorChoice { row }, cx);
            }
            EditorRow::Shelf(kind) => {
                if let Some(editor) = &mut self.look.editor {
                    editor.toggle_shelf(kind);
                }
                self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
                self.refresh(cx);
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
        }
        cx.notify();
    }

    /// Close the editor and keep what changed.
    pub(super) fn close_editor(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.look.editor.take() else {
            return;
        };
        let mut draft = editor.draft;
        let theme_changed = draft != editor.original;
        let mut active = editor.source.clone();
        if theme_changed {
            draft.layout = Some(editor.layout);
            let id = match &editor.source {
                ThemeRef::User(id) => id.clone(),
                ThemeRef::BuiltIn(_) => {
                    if draft.name == editor.original.name {
                        let name = t_args(
                            "bigpicture.theme.copy_name",
                            &[("name", draft.name.as_str())],
                        );
                        draft.name = name.chars().take(MAX_NAME).collect();
                    }
                    store::new_id(&draft.name, self.look.user.iter().map(|u| u.id.as_str()))
                }
            };
            match self.look.user.iter_mut().find(|u| u.id == id) {
                Some(user) => user.theme = draft.clone(),
                None => self.look.user.push(store::UserTheme {
                    id: id.clone(),
                    theme: draft.clone(),
                }),
            }
            let (save_id, save_theme) = (id.clone(), draft.clone());
            let task = blocking(cx, move || {
                store::save(&store::themes_dir(), &save_id, &save_theme)
            });
            cx.spawn(async move |_, cx| {
                if let Err(e) = task.await {
                    cx.update(|cx| {
                        if let Some(window) = cx.active_window() {
                            let _ = window.update(cx, |_, window, cx| {
                                notify_error(window, t("bigpicture.theme.error.save"), &e, cx)
                            });
                        }
                    });
                }
            })
            .detach();
            active = ThemeRef::User(id);
        }
        self.look.active = active.clone();
        self.look.layout = editor.layout;
        self.look.resolve();
        let layout = editor.layout.id().to_owned();
        let setting = active.setting();
        let b = irori_ui::backend(cx);
        irori_ui::state::run_infallible(cx, async move {
            b.settings.update_app(|app| {
                app.ui.big_picture_layout = layout;
                app.ui.big_picture_theme = setting;
            })
        })
        .detach();
        self.refresh(cx);
        cx.notify();
    }

    /// Persist a newly selected Home layout immediately.
    pub(crate) fn set_home_layout(&mut self, layout: HomeLayout, cx: &mut Context<Self>) {
        self.look.layout = layout;
        let b = irori_ui::backend(cx);
        irori_ui::state::run_infallible(cx, async move {
            b.settings
                .update_app(|app| app.ui.big_picture_layout = layout.id().to_owned())
        })
        .detach();
        self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
        cx.notify();
    }

    /// Delete the user's theme `id` (asked first, see `Overlay::DeleteTheme`)
    /// and go back to Irori's own.
    pub(super) fn delete_theme(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.look.user.retain(|u| u.id != id);
        let default = ThemeRef::BuiltIn(gallery::DEFAULT_ID.into());
        if let Some(editor) = &mut self.look.editor {
            editor.load(default.clone(), gallery::all()[0].theme.clone());
            editor.ix = 0;
        }
        if self.look.active == ThemeRef::User(id.clone()) {
            self.look.active = default.clone();
            self.look.resolve();
            let b = irori_ui::backend(cx);
            irori_ui::state::run_infallible(cx, async move {
                b.settings
                    .update_app(|app| app.ui.big_picture_theme = default.setting())
            })
            .detach();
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
                .bg(c.popover.opacity(0.94))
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
                        .child(
                            v_flex()
                                .absolute()
                                .left_0()
                                .right_0()
                                .children(items)
                                .with_spring(
                                    "bp-editor-scroll",
                                    SpringAnimation::new(SCROLL_SPRING).to(scroll),
                                    |el, v: f32| el.top(rems(-v)),
                                ),
                        ),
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
            .child(div().flex_1().min_w_0().truncate().child(label))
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
                                div()
                                    .flex_shrink_0()
                                    .size(rems(1.05))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(fg.opacity(0.5))
                                    .bg(rgb.hsla()),
                            )
                        })
                        .child(div().min_w_0().truncate().child(value))
                        .when(row.is_picker(), |d| {
                            d.child(Icon::new(IconName::ChevronDown).xsmall())
                        }),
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
