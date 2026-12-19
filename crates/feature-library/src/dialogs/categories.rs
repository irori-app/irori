//! Managing categories of both kinds: create, rename, pin, colour and
//! delete manual ones, create, edit, pin, colour and delete smart ones
//! (edited in [`super::smart`]); export and import them as a file
//! (`irori_services::category_file`); choosing the manual categories of one
//! game; and the small "New category" dialog used from a game's menu.
//! Names are unique across both kinds.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::InputState;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{
    Selectable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, rems,
};
use irori_core::GameId;
use irori_services::smart_categories::format_hex_colour;
use irori_services::{Backend, CategoryLook, CategoryRef};
use irori_ui::categories::CategoryEntry;
use irori_ui::components::{
    ColorWheel, ColorWheelLabels, ColorWheelPick, ColorWheelReset, Pill, close_modal_button,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::icon_halo;
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use super::collection_look::{capsule_input, collection_quick_swatches, initial_wheel_hex};
use super::{
    CapsuleBtnExt as _, centered_empty, danger_btn, ghost_btn, icon_btn, inline_rename_row,
    labeled_input, muted_sm, muted_xs, open_modal, open_modal_focused, outline_btn, primary_btn,
    subscribe_enter, text,
};
use crate::filters_panel::active_filters;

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
    if existing
        .into_iter()
        .any(|e| e.to_lowercase() == lower && Some(e.as_str()) != renaming)
    {
        return Err(NameError::Exists);
    }
    Ok(name.to_string())
}

fn existing_categories(cx: &App) -> Vec<String> {
    let user = &models(cx).library.read(cx).user;
    user.categories
        .keys()
        .cloned()
        .chain(user.smart_categories.values().map(|c| c.name.clone()))
        .collect()
}

fn userdata(cx: &App, f: impl FnOnce(&irori_services::UserDataService) + Send + 'static) {
    let b = backend(cx);
    irori_ui::state::run_infallible(cx, async move { f(&b.userdata) }).detach();
}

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
        let (target_for_cb, weak_self) = (Rc::clone(&colour_target), cx.entity().downgrade());
        let (fallback_hex, swatches) = (initial_wheel_hex(None, cx), collection_quick_swatches(cx));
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
                move |pick, released, _, cx| {
                    let Some(category) = target_for_cb.borrow().clone() else {
                        return;
                    };
                    let next_colour = match &pick {
                        ColorWheelPick::Hex(hex) => format_hex_colour(hex),
                        ColorWheelPick::Named(name) => Some(name.clone()),
                        ColorWheelPick::Cleared => None,
                    };
                    let close = matches!(pick, ColorWheelPick::Named(_) | ColorWheelPick::Cleared);
                    let _ = weak_self.update(cx, |this, cx| {
                        if released {
                            this.preview_colour = None;
                            if close {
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
        Self {
            editing: None,
            confirm_delete: None,
            color_wheel,
            open_colour_for: None,
            colour_target,
            preview_colour: None,
            _subscriptions: vec![cx.observe(&library, |_, _, cx| cx.notify())],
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
            let (initial_hex, fallback_hex, swatches) = (
                initial_wheel_hex(current.as_deref(), cx),
                initial_wheel_hex(None, cx),
                collection_quick_swatches(cx),
            );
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
        self._editing_subscription = Some(subscribe_enter(&input, window, cx, Self::commit_rename));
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
        let (f, t_name) = (from.clone(), to.clone());
        userdata(cx, move |u| u.rename_category(&f, &t_name));
        if let Some(filters) = active_filters(cx) {
            filters.update(cx, |m, cx| m.update(|f| f.rename_category(&from, &to), cx));
        }
        (self.editing, self._editing_subscription) = (None, None);
        cx.notify();
    }

    fn delete(&mut self, category: CategoryRef, cx: &mut Context<Self>) {
        let filters = active_filters(cx);
        match category {
            CategoryRef::Manual(name) => {
                let n = name.clone();
                userdata(cx, move |u| u.delete_category(&n));
                if let Some(f) = filters {
                    f.update(cx, |m, cx| m.update(|f| f.forget_category(&name), cx));
                }
            }
            CategoryRef::Smart(id) => {
                let smart_id = id.clone();
                userdata(cx, move |u| u.delete_smart_category(&smart_id));
                if let Some(f) = filters {
                    f.update(cx, |m, cx| m.update(|f| f.forget_smart(&id), cx));
                }
            }
        }
        self.confirm_delete = None;
        cx.notify();
    }

    fn set_look(category: &CategoryRef, f: impl FnOnce(&mut CategoryLook), cx: &mut App) {
        let mut look = models(cx).library.read(cx).user.category_look(category);
        f(&mut look);
        let category = category.clone();
        userdata(cx, move |u| u.set_category_look(&category, look));
    }

    fn row_actions(
        &self,
        entry: &CategoryEntry,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (pin_cat, colour_cat, del_cat) = (
            entry.category.clone(),
            entry.category.clone(),
            entry.category.clone(),
        );
        let current = entry.colour.clone();
        let edit = match &entry.category {
            CategoryRef::Manual(name) => {
                let name = name.clone();
                icon_btn(
                    "rename",
                    IconName::Pencil,
                    t("library.categories.rename"),
                    cx.listener(move |this, _, w, cx| this.start_rename(name.clone(), w, cx)),
                )
            }
            CategoryRef::Smart(id) => {
                let (disabled, id) = (self.is_unreadable(id, cx), id.clone());
                icon_btn(
                    "edit-smart",
                    IconName::Pencil,
                    t("library.categories.edit_rules"),
                    move |_, w, cx| {
                        w.close_dialog(cx);
                        super::collection::open_collection_dialog(Some(id.clone()), w, cx);
                    },
                )
                .with_disabled(disabled)
            }
        };
        let row_key = match &entry.category {
            CategoryRef::Manual(name) => format!("manual-{name}"),
            CategoryRef::Smart(id) => format!("smart-{id}"),
        };
        let (is_open, wheel, colour_name) = (
            self.open_colour_for.as_ref() == Some(&entry.category),
            self.color_wheel.clone(),
            entry.name.clone(),
        );
        h_flex()
            .gap_1()
            .flex_shrink_0()
            .child(
                icon_btn(
                    "pin",
                    if entry.pinned {
                        IconName::PinOff
                    } else {
                        IconName::Pin
                    },
                    if entry.pinned {
                        t("library.categories.unpin")
                    } else {
                        t("library.categories.pin")
                    },
                    move |_, _, cx| Self::set_look(&pin_cat, |l| l.pinned = !l.pinned, cx),
                )
                .with_toggled(entry.pinned),
            )
            .child(
                Popover::new(SharedString::from(format!(
                    "category-colour-popover-{row_key}"
                )))
                .appearance(false)
                .anchor(Anchor::BottomRight)
                .open(is_open)
                .trigger(
                    Button::new(SharedString::from(format!("category-colour-btn-{row_key}")))
                        .small()
                        .ghost()
                        .rounded_full()
                        .icon(IconName::Palette)
                        .selected(is_open)
                        .tooltip(t("library.categories.colour")),
                )
                .on_open_change(cx.listener(move |this, open: &bool, w, cx| {
                    this.on_colour_popover_change(
                        colour_cat.clone(),
                        colour_name.clone(),
                        current.clone(),
                        *open,
                        w,
                        cx,
                    );
                }))
                .content(move |_, _, cx| irori_ui::surface::popover_frame(wheel.clone(), cx)),
            )
            .child(edit)
            .child(icon_btn(
                "delete",
                IconName::Trash,
                t("library.categories.delete"),
                cx.listener(move |this, _, _, cx| {
                    this.confirm_delete = Some(del_cat.clone());
                    this.editing = None;
                    cx.notify();
                }),
            ))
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
        let (c, name) = (UiColors::of(cx), entry.name.as_str());
        let row_id = SharedString::from(match &entry.category {
            CategoryRef::Manual(n) => format!("category-{n}"),
            CategoryRef::Smart(id) => format!("smart-category-{id}"),
        });
        let base = h_flex()
            .id(row_id)
            .w_full()
            .gap_2()
            .py_2()
            .border_b_1()
            .border_color(c.border);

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
            return base.child(inline_rename_row(
                input,
                primary_btn(
                    "rename-save",
                    t("library.categories.rename"),
                    cx.listener(|this, _, w, cx| this.commit_rename(w, cx)),
                )
                .with_disabled(result.is_err()),
                ghost_btn(
                    "rename-cancel",
                    t("library.common.cancel"),
                    cx.listener(|this, _, _, cx| {
                        (this.editing, this._editing_subscription) = (None, None);
                        cx.notify();
                    }),
                ),
                error,
                cx,
            ));
        }

        if self.confirm_delete.as_ref() == Some(&entry.category) {
            let del_cat = entry.category.clone();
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
                            .child(ghost_btn(
                                "delete-cancel",
                                t("library.common.cancel"),
                                cx.listener(|this, _, _, cx| {
                                    this.confirm_delete = None;
                                    cx.notify();
                                }),
                            ))
                            .child(danger_btn(
                                "delete-confirm",
                                t("library.categories.delete"),
                                cx.listener(move |this, _, _, cx| this.delete(del_cat.clone(), cx)),
                            )),
                    ),
            );
        }

        let shown_colour = self
            .preview_colour
            .as_ref()
            .filter(|(cat, _)| *cat == entry.category)
            .map_or(entry.colour.as_deref(), |(_, col)| col.as_deref());
        let tone = irori_ui::categories::colour(shown_colour, cx).unwrap_or(c.primary);
        let unreadable = entry.is_smart() && !entry.readable;
        base.justify_between()
            .px_2p5()
            .py_1p5()
            .rounded_full()
            .border_1()
            .border_color(c.hairline)
            .bg(c.secondary.opacity(0.28))
            .child(
                h_flex()
                    .min_w_0()
                    .gap_2p5()
                    .items_center()
                    .child(icon_halo(
                        irori_ui::categories::icon_for(&entry.category, entry.icon.as_deref()),
                        tone,
                        rems(1.6),
                        cx,
                    ))
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .truncate()
                            .child(name.to_string()),
                    )
                    .when(entry.count > 0 && !unreadable, |row| {
                        row.child(Pill::neutral(entry.count.to_string().into()).mono())
                    })
                    .when(unreadable, |row| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(c.warn_fg)
                                .truncate()
                                .child(t("library.categories.unreadable")),
                        )
                    }),
            )
            .child(self.row_actions(entry, cx))
    }
}

impl Render for CategoriesDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let categories = {
            let lib = models(cx).library.read(cx);
            irori_ui::categories::entries(&lib.user, &lib.categories)
        };
        let rows: Vec<_> = categories
            .iter()
            .map(|e| self.render_row(e, cx).into_any_element())
            .collect();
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
                        primary_btn(
                            "create-smart-category",
                            t("library.categories.create_smart"),
                            |_, w, cx| {
                                w.close_dialog(cx);
                                super::collection::open_collection_dialog(None, w, cx);
                            },
                        )
                        .with_icon(IconName::Plus),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(
                                outline_btn(
                                    "export-categories",
                                    t("library.categories.export"),
                                    |_, w, cx| export_categories(w, cx),
                                )
                                .with_icon(IconName::Upload)
                                .with_disabled(categories.is_empty()),
                            )
                            .child(
                                outline_btn(
                                    "import-categories",
                                    t("library.categories.import"),
                                    |_, w, cx| import_categories(w, cx),
                                )
                                .with_icon(IconName::Download),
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
                        this.child(centered_empty(
                            IconName::Folder,
                            t("library.categories.empty_manager"),
                            None,
                            cx,
                        ))
                    })
                    .children(rows),
            )
    }
}

fn run_category_file_op<T: Send + 'static>(
    pick: impl std::future::Future<Output = Option<PathBuf>> + 'static,
    work: impl FnOnce(Backend, PathBuf) -> anyhow::Result<T> + Send + 'static,
    on_ok: impl FnOnce(T) -> SharedString + 'static,
    error_title: SharedString,
    window: &mut Window,
    cx: &mut App,
) {
    let b = backend(cx);
    window
        .spawn(cx, async move |cx| {
            let Some(path) = pick.await else { return };
            let Ok(task) = cx.update(|_, cx| {
                irori_ui::run(cx, async move {
                    let worker = b.clone();
                    b.spawn_blocking(move || work(worker, path))
                        .await
                        .map_err(anyhow::Error::from)?
                })
            }) else {
                return;
            };
            let result = task.await;
            let _ = cx.update(|window, cx| {
                let note = match result {
                    Ok(done) => Notification::success(on_ok(done)),
                    Err(e) => Notification::error(format!("{e:#}")).title(error_title),
                };
                window.push_notification(note, cx);
            });
        })
        .detach();
}

pub fn export_categories(window: &mut Window, cx: &mut App) {
    let start = dirs::document_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_default();
    let name = format!(
        "irori-categories-{}.json",
        chrono::Local::now().format("%Y-%m-%d")
    );
    let rx = cx.prompt_for_new_path(&start, Some(&name));
    run_category_file_op(
        async move { rx.await.ok()?.ok()? },
        |b, path| b.export_categories(&path),
        |count| {
            if count == 1 {
                t_args("library.categories.exported_one", &[("count", "1")])
            } else {
                t_args(
                    "library.categories.exported_other",
                    &[("count", &count.to_string())],
                )
            }
        },
        t("library.categories.export_failed"),
        window,
        cx,
    );
}

pub fn import_categories(window: &mut Window, cx: &mut App) {
    let pick = super::pick_path(false, t("library.categories.import"), cx);
    run_category_file_op(
        pick,
        |b, path| b.import_categories(&path),
        import_summary,
        t("library.categories.import_failed"),
        window,
        cx,
    );
}

fn import_summary(done: irori_services::category_file::CategoriesImport) -> SharedString {
    let changed = done.added + done.extended;
    if changed == 0 && done.skipped == 0 {
        return t("library.categories.imported_nothing");
    }
    let mut text = if changed == 1 {
        t_args("library.categories.imported_one", &[("count", "1")])
    } else {
        t_args(
            "library.categories.imported_other",
            &[("count", &changed.to_string())],
        )
    }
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

pub fn open_categories_dialog(game: Option<&GameId>, window: &mut Window, cx: &mut App) {
    match game {
        Some(id) => open_game_categories_dialog(id.clone(), window, cx),
        None => open_manager(window, cx),
    }
}

fn open_manager(window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| CategoriesDialog::new(window, cx));
    open_modal(t("library.categories.title"), 30.0, view, window, cx);
}

pub struct GameCategoriesDialog {
    game: GameId,
    new_name: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl GameCategoriesDialog {
    fn new(game: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let new_name = labeled_input(t("library.categories.new_placeholder"), None, window, cx);
        let library = models(cx).library.clone();
        Self {
            _subscriptions: vec![
                cx.observe(&library, |_, _, cx| cx.notify()),
                subscribe_enter(&new_name, window, cx, Self::create),
            ],
            game,
            new_name,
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
            .map(|(n, set)| (n.clone(), set.contains(&key)))
            .collect();
        let candidate = validate_name(
            &text(&self.new_name, cx),
            entries.iter().map(|(n, _)| n),
            None,
        );
        let empty = entries.is_empty();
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
                        el.child(muted_sm(t("library.categories.empty_game"), cx))
                    })
                    .children(boxes),
            )
            .when(!smart.is_empty(), |el| {
                let names = smart.join(&t("library.filter.list_separator"));
                el.child(muted_xs(
                    t_args("library.menu.in_smart", &[("names", &names)]),
                    cx,
                ))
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
                                outline_btn(
                                    "game-category-create",
                                    t("library.categories.create"),
                                    cx.listener(|this, _, w, cx| this.create(w, cx)),
                                )
                                .with_icon(IconName::Plus)
                                .with_disabled(candidate.is_err()),
                            ),
                    )
                    .when(candidate == Err(NameError::Exists), |el| {
                        el.child(muted_xs(NameError::Exists.message(), cx))
                    }),
            )
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        outline_btn(
                            "game-category-manage",
                            t("library.categories.manage"),
                            |_, w, cx| {
                                w.close_dialog(cx);
                                open_manager(w, cx);
                            },
                        )
                        .with_icon(IconName::Settings2),
                    )
                    .child(primary_btn(
                        "game-category-done",
                        t("library.categories.done"),
                        |_, w, cx| w.close_dialog(cx),
                    )),
            )
    }
}

fn open_game_categories_dialog(game: GameId, window: &mut Window, cx: &mut App) {
    let title = backend(cx)
        .game(&game)
        .map(|g| t_args("library.categories.game_title", &[("title", &g.title)]))
        .unwrap_or_else(|| t("library.categories.title"));
    let view = cx.new(|cx| GameCategoriesDialog::new(game, window, cx));
    open_modal(title, 26.0, view, window, cx);
}

pub struct NewCategoryDialog {
    game: GameId,
    name: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl NewCategoryDialog {
    fn new(game: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = labeled_input(t("library.categories.name_placeholder"), None, window, cx);
        Self {
            _subscriptions: vec![subscribe_enter(&name, window, cx, Self::submit)],
            game,
            name,
        }
    }

    fn target(&self, cx: &App) -> Option<(String, bool)> {
        let (existing, raw) = (existing_categories(cx), text(&self.name, cx));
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
                this.child(muted_xs(t("library.categories.exists_hint"), cx))
            })
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(close_modal_button(
                        "new-category-cancel",
                        t("library.common.cancel"),
                    ))
                    .child(
                        primary_btn(
                            "new-category-create",
                            label,
                            cx.listener(|this, _, w, cx| this.submit(w, cx)),
                        )
                        .with_disabled(target.is_none()),
                    ),
            )
    }
}

pub fn open_new_category_dialog(game: GameId, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| NewCategoryDialog::new(game, window, cx));
    let focus = view.read(cx).name.clone();
    open_modal_focused(
        t("library.categories.new_title"),
        24.0,
        view,
        focus,
        window,
        cx,
    );
}

#[cfg(test)]
#[path = "categories_tests.rs"]
mod tests;
