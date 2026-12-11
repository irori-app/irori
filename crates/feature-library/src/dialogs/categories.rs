//! Managing categories of both kinds: create, rename, pin, colour and
//! delete manual ones, create, edit, pin, colour and delete smart ones
//! (edited in [`super::smart`]); export and import them as a file
//! (`irori_services::category_file`); choosing the manual categories of one
//! game; and the small "New category" dialog used from a game's menu.
//! Names are unique across both kinds.
//!
//! Unlike Heroic, creating a category whose name already exists never wipes
//! its members, renaming onto an existing name is refused instead of
//! overwriting it, names are trimmed, and deleting a selected category only
//! drops it from the library's category filter (the library never switches
//! to "Uncategorized" on its own).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::component::{Icon, Selectable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div,
};
use irori_core::GameId;
use irori_services::smart_categories::format_hex_colour;
use irori_services::{CategoryLook, CategoryRef};
use irori_ui::categories::CategoryEntry;
use irori_ui::components::{ColorWheel, ColorWheelLabels, ColorWheelPick, ColorWheelReset};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::collection_look::{capsule_input, collection_quick_swatches, initial_wheel_hex};
use super::{dialog_width, text};
use crate::filters_panel::active_filters;

/// Why a category name cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameError {
    Empty,
    Exists,
    Unchanged,
}

impl NameError {
    pub fn message(self) -> SharedString {
        match self {
            NameError::Empty => t("library.categories.name_empty"),
            NameError::Exists => t("library.categories.name_exists"),
            NameError::Unchanged => SharedString::default(),
        }
    }
}

/// Validate a new or renamed category name against the existing ones
/// (compared without regard to case). `renaming` is the current name when
/// renaming; changing only its case is allowed.
pub fn validate_name<'a>(
    raw: &str,
    existing: impl IntoIterator<Item = &'a String>,
    renaming: Option<&str>,
) -> Result<String, NameError> {
    let name = raw.trim();
    if name.is_empty() {
        return Err(NameError::Empty);
    }
    if renaming == Some(name) {
        return Err(NameError::Unchanged);
    }
    let lower = name.to_lowercase();
    let taken = existing
        .into_iter()
        .any(|e| e.to_lowercase() == lower && Some(e.as_str()) != renaming);
    if taken {
        return Err(NameError::Exists);
    }
    Ok(name.to_string())
}

/// Every category name of both kinds.
fn existing_categories(cx: &App) -> Vec<String> {
    let user = &models(cx).library.read(cx).user;
    user.categories
        .keys()
        .cloned()
        .chain(user.smart_categories.values().map(|c| c.name.clone()))
        .collect()
}

/// Run a user-data change on the backend runtime (it writes a file).
fn userdata(cx: &App, f: impl FnOnce(&irori_services::UserDataService) + Send + 'static) {
    let b = backend(cx);
    irori_ui::state::run_infallible(cx, async move { f(&b.userdata) }).detach();
}

/// The category manager.
pub struct CategoriesDialog {
    editing: Option<(String, Entity<InputState>)>,
    confirm_delete: Option<CategoryRef>,
    color_wheel: Entity<ColorWheel>,
    open_colour_for: Option<CategoryRef>,
    colour_target: Rc<RefCell<Option<CategoryRef>>>,
    preview_colour: Option<(CategoryRef, Option<String>)>,
    _subscriptions: Vec<Subscription>,
    _editing_subscription: Option<Subscription>,
}

impl CategoriesDialog {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let colour_target: Rc<RefCell<Option<CategoryRef>>> = Rc::new(RefCell::new(None));
        let target_for_cb = Rc::clone(&colour_target);
        let weak_self = cx.entity().downgrade();
        let fallback_hex = initial_wheel_hex(None, cx);
        let swatches = collection_quick_swatches(cx);
        let color_wheel = cx.new(|cx| {
            ColorWheel::new(
                &fallback_hex,
                &fallback_hex,
                ColorWheelReset::Clear { has_value: false },
                None,
                ColorWheelLabels::standard(
                    t("library.categories.colour"),
                    t("ui.category.colour.none"),
                ),
                swatches,
                move |pick, released, _window, cx| {
                    let Some(category) = target_for_cb.borrow().clone() else {
                        return;
                    };
                    let next_colour = match &pick {
                        ColorWheelPick::Hex(hex) => format_hex_colour(hex),
                        ColorWheelPick::Named(name) => Some(name.clone()),
                        ColorWheelPick::Cleared => None,
                    };
                    let close_popover =
                        matches!(pick, ColorWheelPick::Named(_) | ColorWheelPick::Cleared);
                    let _ = weak_self.update(cx, |this, cx| {
                        if released {
                            this.preview_colour = None;
                            if close_popover {
                                this.open_colour_for = None;
                            }
                            let next = next_colour.clone();
                            Self::set_look(&category, move |l| l.colour = next, cx);
                        } else {
                            this.preview_colour = Some((category.clone(), next_colour.clone()));
                        }
                        cx.notify();
                    });
                },
                window,
                cx,
            )
        });
        let library = models(cx).library.clone();
        let subscriptions = vec![cx.observe(&library, |_, _, cx| cx.notify())];
        Self {
            editing: None,
            confirm_delete: None,
            color_wheel,
            open_colour_for: None,
            colour_target,
            preview_colour: None,
            _subscriptions: subscriptions,
            _editing_subscription: None,
        }
    }

    fn on_colour_popover_change(
        &mut self,
        category: CategoryRef,
        name: String,
        current: Option<String>,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if open {
            self.open_colour_for = Some(category.clone());
            *self.colour_target.borrow_mut() = Some(category);
            self.preview_colour = None;
            let initial_hex = initial_wheel_hex(current.as_deref(), cx);
            let fallback_hex = initial_wheel_hex(None, cx);
            let swatches = collection_quick_swatches(cx);
            self.color_wheel.update(cx, |w, cx| {
                w.set_quick_swatches(swatches, cx);
                w.rebind(
                    name.into(),
                    &initial_hex,
                    &fallback_hex,
                    ColorWheelReset::Clear {
                        has_value: current.is_some(),
                    },
                    None,
                    window,
                    cx,
                );
            });
        } else if self.open_colour_for.as_ref() == Some(&category) {
            self.open_colour_for = None;
            self.preview_colour = None;
        }
        cx.notify();
    }

    fn start_rename(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name.clone()));
        input.update(cx, |s, cx| s.focus(window, cx));
        self._editing_subscription =
            Some(
                cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
                    InputEvent::Change => cx.notify(),
                    InputEvent::PressEnter { .. } => this.commit_rename(window, cx),
                    _ => {}
                }),
            );
        self.editing = Some((name, input));
        self.confirm_delete = None;
        cx.notify();
    }

    fn rename_result(&self, cx: &App) -> Option<(String, Result<String, NameError>)> {
        let (from, input) = self.editing.as_ref()?;
        Some((
            from.clone(),
            validate_name(&text(input, cx), &existing_categories(cx), Some(from)),
        ))
    }

    fn commit_rename(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Some((from, Ok(to))) = self.rename_result(cx) else {
            return;
        };
        {
            let (from, to) = (from.clone(), to.clone());
            userdata(cx, move |u| u.rename_category(&from, &to));
        }
        if let Some(filters) = active_filters(cx) {
            filters.update(cx, |m, cx| m.update(|f| f.rename_category(&from, &to), cx));
        }
        self.editing = None;
        self._editing_subscription = None;
        cx.notify();
    }

    fn delete(&mut self, category: CategoryRef, cx: &mut Context<Self>) {
        let filters = active_filters(cx);
        match category {
            CategoryRef::Manual(name) => {
                {
                    let name = name.clone();
                    userdata(cx, move |u| u.delete_category(&name));
                }
                if let Some(filters) = filters {
                    filters.update(cx, |m, cx| m.update(|f| f.forget_category(&name), cx));
                }
            }
            CategoryRef::Smart(id) => {
                {
                    let id = id.clone();
                    userdata(cx, move |u| u.delete_smart_category(&id));
                }
                if let Some(filters) = filters {
                    filters.update(cx, |m, cx| m.update(|f| f.forget_smart(&id), cx));
                }
            }
        }
        self.confirm_delete = None;
        cx.notify();
    }

    /// Pin or unpin, or recolour, a category of either kind.
    fn set_look(category: &CategoryRef, f: impl FnOnce(&mut CategoryLook), cx: &mut App) {
        let mut look = models(cx).library.read(cx).user.category_look(category);
        f(&mut look);
        let category = category.clone();
        userdata(cx, move |u| u.set_category_look(&category, look));
    }

    /// The buttons of a category's row: pin, colour, edit and delete.
    fn row_actions(
        &self,
        entry: &CategoryEntry,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (pin_category, colour_category) = (entry.category.clone(), entry.category.clone());
        let current = entry.colour.clone();
        let edit = match &entry.category {
            CategoryRef::Manual(name) => {
                let name = name.clone();
                Button::new("rename")
                    .small()
                    .ghost()
                    .rounded_full()
                    .icon(IconName::Pencil)
                    .tooltip(t("library.categories.rename"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.start_rename(name.clone(), window, cx)
                    }))
            }
            CategoryRef::Smart(id) => {
                let id = id.clone();
                Button::new("edit-smart")
                    .small()
                    .ghost()
                    .rounded_full()
                    .icon(IconName::Pencil)
                    .tooltip(t("library.categories.edit_rules"))
                    .disabled(self.is_unreadable(&id, cx))
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        super::collection::open_collection_dialog(Some(id.clone()), window, cx);
                    })
            }
        };
        let delete_category = entry.category.clone();
        h_flex()
            .gap_1()
            .flex_shrink_0()
            .child(
                Button::new("pin")
                    .small()
                    .ghost()
                    .rounded_full()
                    .icon(if entry.pinned {
                        IconName::PinOff
                    } else {
                        IconName::Pin
                    })
                    .selected(entry.pinned)
                    .tooltip(if entry.pinned {
                        t("library.categories.unpin")
                    } else {
                        t("library.categories.pin")
                    })
                    .on_click(move |_, _, cx| {
                        Self::set_look(&pin_category, |l| l.pinned = !l.pinned, cx)
                    }),
            )
            .child({
                let row_key = match &entry.category {
                    CategoryRef::Manual(name) => format!("manual-{name}"),
                    CategoryRef::Smart(id) => format!("smart-{id}"),
                };
                let popover_id = SharedString::from(format!("category-colour-popover-{row_key}"));
                let button_id = SharedString::from(format!("category-colour-btn-{row_key}"));
                let colour_name = entry.name.clone();
                let is_open = self.open_colour_for.as_ref() == Some(&entry.category);
                let wheel = self.color_wheel.clone();
                Popover::new(popover_id)
                    .appearance(false)
                    .anchor(Anchor::BottomRight)
                    .open(is_open)
                    .trigger(
                        Button::new(button_id)
                            .small()
                            .ghost()
                            .rounded_full()
                            .icon(IconName::Palette)
                            .selected(is_open)
                            .tooltip(t("library.categories.colour")),
                    )
                    .on_open_change(cx.listener(move |this, open: &bool, window, cx| {
                        this.on_colour_popover_change(
                            colour_category.clone(),
                            colour_name.clone(),
                            current.clone(),
                            *open,
                            window,
                            cx,
                        );
                    }))
                    .content(move |_, _, cx| irori_ui::surface::popover_frame(wheel.clone(), cx))
            })
            .child(edit)
            .child(
                Button::new("delete")
                    .small()
                    .ghost()
                    .icon(IconName::Trash)
                    .tooltip(t("library.categories.delete"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.confirm_delete = Some(delete_category.clone());
                        this.editing = None;
                        cx.notify();
                    })),
            )
    }

    fn is_unreadable(&self, id: &str, cx: &App) -> bool {
        models(cx)
            .library
            .read(cx)
            .user
            .smart_categories
            .get(id)
            .is_some_and(|c| c.is_unreadable())
    }

    fn render_row(&self, entry: &CategoryEntry, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let name = entry.name.as_str();
        let row_id = SharedString::from(match &entry.category {
            CategoryRef::Manual(name) => format!("category-{name}"),
            CategoryRef::Smart(id) => format!("smart-category-{id}"),
        });
        let base = h_flex()
            .id(row_id)
            .w_full()
            .gap_2()
            .py_2()
            .border_b_1()
            .border_color(cx.theme().border);

        if let Some((from, input)) = self
            .editing
            .as_ref()
            .filter(|(n, _)| entry.category == CategoryRef::Manual(n.clone()))
        {
            let result = validate_name(
                &text(input, cx),
                &existing_categories(cx),
                Some(from.as_str()),
            );
            let error = match result {
                Err(e @ (NameError::Exists | NameError::Empty)) => Some(e.message()),
                _ => None,
            };
            return base.child(
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(div().flex_1().min_w_0().child(Input::new(input).small()))
                            .child(
                                Button::new("rename-save")
                                    .small()
                                    .primary()
                                    .label(t("library.categories.rename"))
                                    .disabled(result.is_err())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.commit_rename(window, cx)
                                    })),
                            )
                            .child(
                                Button::new("rename-cancel")
                                    .small()
                                    .ghost()
                                    .label(t("library.common.cancel"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.editing = None;
                                        this._editing_subscription = None;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .when_some(error, |this, e| {
                        this.child(div().text_xs().text_color(cx.theme().danger).child(e))
                    }),
            );
        }

        if self.confirm_delete.as_ref() == Some(&entry.category) {
            let delete_category = entry.category.clone();
            return base.child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .justify_between()
                    .child(div().min_w_0().text_sm().child(t_args(
                        "library.categories.delete_confirm",
                        &[("name", name)],
                    )))
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_shrink_0()
                            .child(
                                Button::new("delete-cancel")
                                    .small()
                                    .ghost()
                                    .label(t("library.common.cancel"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.confirm_delete = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("delete-confirm")
                                    .small()
                                    .danger()
                                    .label(t("library.categories.delete"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.delete(delete_category.clone(), cx)
                                    })),
                            ),
                    ),
            );
        }

        let shown_colour = self
            .preview_colour
            .as_ref()
            .filter(|(cat, _)| *cat == entry.category)
            .map_or(entry.colour.as_deref(), |(_, c)| c.as_deref());
        let actions = self.row_actions(entry, cx);
        let colour = irori_ui::categories::colour(shown_colour, cx);
        let theme = cx.theme();
        let surface = theme.popover;
        let tone = colour.unwrap_or(theme.primary);
        let icon_ink = irori_ui::style::legible(tone, &[surface], 4.5, cx);
        let hairline = irori_ui::surface::hairline_color(cx);
        let unreadable = entry.is_smart() && !entry.readable;
        base.justify_between()
            .px_2p5()
            .py_1p5()
            .rounded_full()
            .border_1()
            .border_color(hairline)
            .bg(theme.secondary.opacity(0.28))
            .child(
                h_flex()
                    .min_w_0()
                    .gap_2p5()
                    .items_center()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(gpui_kit::rems(1.6))
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(tone.opacity(0.16))
                            .border_1()
                            .border_color(tone.opacity(0.32))
                            .child(
                                Icon::new(irori_ui::categories::icon_for(
                                    &entry.category,
                                    entry.icon.as_deref(),
                                ))
                                .xsmall()
                                .text_color(icon_ink),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .truncate()
                            .child(name.to_string()),
                    )
                    .when(entry.count > 0 && !unreadable, |row| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .px_1p5()
                                .py(gpui_kit::px(1.))
                                .rounded_full()
                                .bg(theme.secondary.opacity(0.6))
                                .border_1()
                                .border_color(hairline)
                                .font_family(theme.mono_font_family.clone())
                                .text_xs()
                                .text_color(muted)
                                .child(entry.count.to_string()),
                        )
                    })
                    .when(unreadable, |row| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(theme.warning)
                                .truncate()
                                .child(t("library.categories.unreadable")),
                        )
                    }),
            )
            .child(actions)
    }
}

impl Render for CategoriesDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let categories = {
            let lib = models(cx).library.read(cx);
            irori_ui::categories::entries(&lib.user, &lib.categories)
        };
        let mut rows = Vec::with_capacity(categories.len());
        for entry in &categories {
            rows.push(self.render_row(entry, cx).into_any_element());
        }
        let theme = cx.theme();
        let hairline = irori_ui::surface::hairline_color(cx);

        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .child(
                        Button::new("create-smart-category")
                            .primary()
                            .small()
                            .rounded_full()
                            .icon(IconName::Plus)
                            .label(t("library.categories.create_smart"))
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                super::collection::open_collection_dialog(None, window, cx);
                            }),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(
                                Button::new("export-categories")
                                    .small()
                                    .outline()
                                    .rounded_full()
                                    .icon(IconName::Upload)
                                    .label(t("library.categories.export"))
                                    .disabled(categories.is_empty())
                                    .on_click(|_, window, cx| export_categories(window, cx)),
                            )
                            .child(
                                Button::new("import-categories")
                                    .small()
                                    .outline()
                                    .rounded_full()
                                    .icon(IconName::Download)
                                    .label(t("library.categories.import"))
                                    .on_click(|_, window, cx| import_categories(window, cx)),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .id("category-list")
                    .gap_1p5()
                    .max_h_96()
                    .overflow_y_scroll()
                    .when(categories.is_empty(), |this| {
                        this.child(
                            v_flex()
                                .py_6()
                                .gap_2()
                                .items_center()
                                .justify_center()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .size(gpui_kit::rems(2.4))
                                        .rounded_full()
                                        .bg(theme.secondary.opacity(0.5))
                                        .border_1()
                                        .border_color(hairline)
                                        .child(
                                            Icon::new(IconName::Folder)
                                                .small()
                                                .text_color(theme.muted_foreground),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(theme.muted_foreground)
                                        .child(t("library.categories.empty_manager")),
                                ),
                        )
                    })
                    .children(rows),
            )
    }
}

/// Ask where to save the categories of both kinds, then write them.
pub fn export_categories(window: &mut Window, cx: &mut App) {
    let start = dirs::document_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_default();
    let name = format!(
        "irori-categories-{}.json",
        chrono::Local::now().format("%Y-%m-%d")
    );
    let rx = cx.prompt_for_new_path(&start, Some(&name));
    let b = backend(cx);
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(path))) = rx.await else { return };
            let task = cx.update(|_, cx| {
                irori_ui::run(cx, async move {
                    let writer = b.clone();
                    b.spawn_blocking(move || writer.export_categories(&path))
                        .await
                        .map_err(anyhow::Error::from)?
                })
            });
            let Ok(task) = task else { return };
            let result = task.await;
            let _ = cx.update(|window, cx| {
                let note = match result {
                    Ok(count) => Notification::success(t_args(
                        if count == 1 {
                            "library.categories.exported_one"
                        } else {
                            "library.categories.exported_other"
                        },
                        &[("count", &count.to_string())],
                    )),
                    Err(e) => Notification::error(format!("{e:#}"))
                        .title(t("library.categories.export_failed")),
                };
                window.push_notification(note, cx);
            });
        })
        .detach();
}

/// Ask for a categories file (or an Irori backup) and merge its categories.
pub fn import_categories(window: &mut Window, cx: &mut App) {
    let pick = super::pick_path(false, t("library.categories.import"), cx);
    let b = backend(cx);
    window
        .spawn(cx, async move |cx| {
            let Some(path) = pick.await else { return };
            let task = cx.update(|_, cx| {
                irori_ui::run(cx, async move {
                    let worker = b.clone();
                    b.spawn_blocking(move || worker.import_categories(&path))
                        .await
                        .map_err(anyhow::Error::from)?
                })
            });
            let Ok(task) = task else { return };
            let result = task.await;
            let _ = cx.update(|window, cx| {
                let note = match result {
                    Ok(done) => Notification::success(import_summary(done)),
                    Err(e) => Notification::error(format!("{e:#}"))
                        .title(t("library.categories.import_failed")),
                };
                window.push_notification(note, cx);
            });
        })
        .detach();
}

/// What an import did, in one sentence.
fn import_summary(done: irori_services::category_file::CategoriesImport) -> SharedString {
    let changed = done.added + done.extended;
    if changed == 0 && done.skipped == 0 {
        return t("library.categories.imported_nothing");
    }
    let mut text = t_args(
        if changed == 1 {
            "library.categories.imported_one"
        } else {
            "library.categories.imported_other"
        },
        &[("count", &changed.to_string())],
    )
    .to_string();
    if done.skipped > 0 {
        text.push(' ');
        text.push_str(&t_args(
            "library.categories.import_skipped",
            &[("count", &done.skipped.to_string())],
        ));
    }
    text.into()
}

/// Open the category manager (`None`), or the categories of one game.
pub fn open_categories_dialog(game: Option<&GameId>, window: &mut Window, cx: &mut App) {
    match game {
        Some(id) => open_game_categories_dialog(id.clone(), window, cx),
        None => open_manager(window, cx),
    }
}

fn open_manager(window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| CategoriesDialog::new(window, cx));
    let width = dialog_width(window, 30.);
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .title(t("library.categories.title"))
            .w(width)
            .child(view.clone())
    });
}

/// The categories of one game: a checkbox per category, plus creating a new
/// category the game joins right away.
pub struct GameCategoriesDialog {
    game: GameId,
    new_name: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl GameCategoriesDialog {
    fn new(game: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let new_name = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("library.categories.new_placeholder"))
        });
        let library = models(cx).library.clone();
        let subscriptions = vec![
            cx.observe(&library, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &new_name,
                window,
                |this, _, event, window, cx| match event {
                    InputEvent::Change => cx.notify(),
                    InputEvent::PressEnter { .. } => this.create(window, cx),
                    _ => {}
                },
            ),
        ];
        Self {
            game,
            new_name,
            _subscriptions: subscriptions,
        }
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(name) = validate_name(&text(&self.new_name, cx), &existing_categories(cx), None)
        else {
            return;
        };
        let game = self.game.clone();
        userdata(cx, move |u| {
            u.create_category(&name);
            u.set_category(&game, &name, true);
        });
        self.new_name
            .update(cx, |s, cx| s.set_value(SharedString::default(), window, cx));
        cx.notify();
    }
}

impl Render for GameCategoriesDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let key = self.game.key();
        let entries: Vec<(String, bool)> = models(cx)
            .library
            .read(cx)
            .user
            .categories
            .iter()
            .map(|(name, set)| (name.clone(), set.contains(&key)))
            .collect();
        let candidate = validate_name(
            &text(&self.new_name, cx),
            entries.iter().map(|(n, _)| n),
            None,
        );
        let muted = cx.theme().muted_foreground;
        let empty = entries.is_empty();
        // Smart categories follow their rules: named here, not ticked.
        let smart: Vec<String> = {
            let lib = models(cx).library.read(cx);
            lib.user
                .categories_in_order()
                .into_iter()
                .filter(|(c, _)| {
                    matches!(c, CategoryRef::Smart(_))
                        && irori_ui::categories::contains(c, &self.game, &lib.user, &lib.categories)
                })
                .map(|(_, name)| name)
                .collect()
        };
        let boxes = entries.into_iter().enumerate().map(|(ix, (name, member))| {
            let game = self.game.clone();
            Checkbox::new(SharedString::from(format!("game-category-{ix}")))
                .label(name.clone())
                .checked(member)
                .on_change(move |on: &bool, _, cx| {
                    let (game, name, on) = (game.clone(), name.clone(), *on);
                    userdata(cx, move |u| u.set_category(&game, &name, on));
                })
        });
        v_flex()
            .gap_3()
            .child(
                v_flex()
                    .id("game-category-list")
                    .gap_2()
                    .max_h_80()
                    .overflow_y_scroll()
                    .when(empty, |el| {
                        el.child(
                            div()
                                .text_sm()
                                .text_color(muted)
                                .child(t("library.categories.empty_game")),
                        )
                    })
                    .children(boxes),
            )
            .when(!smart.is_empty(), |el| {
                let names = smart.join(&t("library.filter.list_separator"));
                el.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(t_args("library.menu.in_smart", &[("names", &names)])),
                )
            })
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().flex_1().min_w_0().child(capsule_input(
                                &self.new_name,
                                None,
                                false,
                                false,
                                window,
                                cx,
                            )))
                            .child(
                                Button::new("game-category-create")
                                    .outline()
                                    .rounded_full()
                                    .icon(IconName::Plus)
                                    .label(t("library.categories.create"))
                                    .disabled(candidate.is_err())
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.create(window, cx)),
                                    ),
                            ),
                    )
                    .when(candidate == Err(NameError::Exists), |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(NameError::Exists.message()),
                        )
                    }),
            )
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        Button::new("game-category-manage")
                            .outline()
                            .rounded_full()
                            .icon(IconName::Settings2)
                            .label(t("library.categories.manage"))
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                open_manager(window, cx);
                            }),
                    )
                    .child(
                        Button::new("game-category-done")
                            .primary()
                            .rounded_full()
                            .label(t("library.categories.done"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    }
}

/// Open the categories of one game.
fn open_game_categories_dialog(game: GameId, window: &mut Window, cx: &mut App) {
    let title = backend(cx)
        .game(&game)
        .map(|g| t_args("library.categories.game_title", &[("title", &g.title)]))
        .unwrap_or_else(|| t("library.categories.title"));
    let view = cx.new(|cx| GameCategoriesDialog::new(game, window, cx));
    let width = dialog_width(window, 26.);
    window.open_dialog(cx, move |dialog, _, _| {
        dialog.title(title.clone()).w(width).child(view.clone())
    });
}

/// Creates a category and adds one game to it.
pub struct NewCategoryDialog {
    game: GameId,
    name: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl NewCategoryDialog {
    fn new(game: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("library.categories.name_placeholder"))
        });
        let subscriptions = vec![
            cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                _ => {}
            }),
        ];
        Self {
            game,
            name,
            _subscriptions: subscriptions,
        }
    }

    /// The category to add the game to, and whether it must be created.
    fn target(&self, cx: &App) -> Option<(String, bool)> {
        let existing = existing_categories(cx);
        let raw = text(&self.name, cx);
        match validate_name(&raw, &existing, None) {
            Ok(name) => Some((name, true)),
            Err(NameError::Exists) => existing
                .into_iter()
                .find(|e| e.to_lowercase() == raw.to_lowercase())
                .map(|e| (e, false)),
            Err(_) => None,
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((name, create)) = self.target(cx) else {
            return;
        };
        let game = self.game.clone();
        userdata(cx, move |u| {
            if create {
                u.create_category(&name);
            }
            u.set_category(&game, &name, true);
        });
        window.close_dialog(cx);
    }
}

impl Render for NewCategoryDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let target = self.target(cx);
        let label = match &target {
            Some((name, false)) => t_args("library.categories.add_to", &[("name", name)]),
            _ => t("library.categories.create"),
        };
        v_flex()
            .gap_3()
            .child(capsule_input(&self.name, None, false, false, window, cx))
            .when(matches!(target, Some((_, false))), |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(t("library.categories.exists_hint")),
                )
            })
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("new-category-cancel")
                            .outline()
                            .rounded_full()
                            .label(t("library.common.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("new-category-create")
                            .primary()
                            .rounded_full()
                            .label(label)
                            .disabled(target.is_none())
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    ),
            )
    }
}

/// Ask for a category name, create it if needed and add `game` to it.
pub fn open_new_category_dialog(game: GameId, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| NewCategoryDialog::new(game, window, cx));
    let width = dialog_width(window, 24.);
    let focus = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if focus.replace(false) {
            let input = view.read(cx).name.clone();
            input.focus_handle(cx).focus(window, cx);
        }
        dialog
            .title(t("library.categories.new_title"))
            .w(width)
            .child(view.clone())
    });
}

#[cfg(test)]
#[path = "categories_tests.rs"]
mod tests;
