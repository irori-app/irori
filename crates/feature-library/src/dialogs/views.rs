//! The "Save view" dialog and the view manager (rename, reorder, delete with
//! an undo).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div,
};
use irori_settings_schema::settings::LibraryLayout;
use irori_ui::components::{close_modal_button, modal_footer};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;

use super::{
    CapsuleBtnExt as _, error_xs, ghost_btn, icon_btn, inline_rename_row, labeled_input, muted_sm,
    muted_xs, open_modal, open_modal_focused, primary_btn, subscribe_enter, text,
};
use crate::filters_panel::active_filters;
use crate::views::{self, ViewsModel};

pub(crate) fn delete_view_with_undo(id: u64, window: &mut Window, cx: &mut App) {
    let model = views::saved_views(cx);
    let Some((at, removed)) = model.update(cx, |m, cx| m.update(|v| v.remove(id), cx)) else {
        return;
    };
    let (name, model) = (removed.label(), model.downgrade());
    window.push_notification(
        Notification::info(t_args("library.views.deleted", &[("name", &name)]))
            .action(move |_, _, cx| {
                let (note, model, removed) =
                    (cx.entity().downgrade(), model.clone(), removed.clone());
                Button::new("undo-delete-view")
                    .label(t("library.bulk.undo"))
                    .small()
                    .on_click(move |_, window, cx| {
                        let removed = removed.clone();
                        let _ = model.update(cx, |m, cx| m.update(|v| v.restore(at, removed), cx));
                        let _ = note.update(cx, |n, cx| n.dismiss(window, cx));
                    })
            })
            .autohide(true),
        cx,
    );
}

fn layout_label(layout: LibraryLayout) -> SharedString {
    match layout {
        LibraryLayout::Grid => t("library.toolbar.grid"),
        LibraryLayout::List => t("library.toolbar.list"),
        LibraryLayout::Focus => t("library.toolbar.focus"),
    }
}

pub struct SaveViewDialog {
    name: Entity<InputState>,
    layout: LibraryLayout,
    save_layout: bool,
    _subscriptions: Vec<Subscription>,
}

impl SaveViewDialog {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = labeled_input(t("library.views.name_placeholder"), None, window, cx);
        let layout = crate::view::remove::active_library(cx)
            .map(|v| v.read(cx).current_layout())
            .unwrap_or_else(|| crate::library_layout(cx));
        Self {
            _subscriptions: vec![subscribe_enter(&name, window, cx, Self::save)],
            name,
            layout,
            save_layout: true,
        }
    }

    fn result(&self, cx: &mut App) -> Result<String, views::NameError> {
        views::saved_views(cx)
            .read(cx)
            .views()
            .validate_name(&text(&self.name, cx), None)
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(name) = self.result(cx) else { return };
        let Some(filter) = active_filters(cx).map(|f| f.read(cx).filter().clone()) else {
            return;
        };
        let pinned_layout = self.save_layout.then_some(self.layout);
        let saved = views::saved_views(cx).update(cx, |m, cx| {
            m.update(|v| v.add(&name, &filter, pinned_layout), cx)
        });
        window.close_dialog(cx);
        if saved.is_ok() {
            window.push_notification(
                Notification::success(t_args("library.views.saved", &[("name", &name)])),
                cx,
            );
        }
    }
}

impl Render for SaveViewDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let result = self.result(cx);
        let error = matches!(&result, Err(views::NameError::Exists))
            .then(|| views::NameError::Exists.message());
        let mut summary = active_filters(cx)
            .map(|f| {
                f.read(cx)
                    .filter()
                    .describe(&irori_ui::models(cx).library.read(cx).user)
            })
            .unwrap_or_default();
        let layout_name = layout_label(self.layout);
        if self.save_layout {
            summary.push(
                t_args("library.views.summary_layout", &[("layout", &layout_name)]).to_string(),
            );
        }
        v_flex()
            .gap_3()
            .child(muted_sm(t("library.views.save_description"), cx))
            .child(Input::new(&self.name))
            .when_some(error, |d, e| d.child(error_xs(e, cx)))
            .child(
                Checkbox::new("save-view-layout")
                    .label(t_args(
                        "library.views.save_layout",
                        &[("layout", &layout_name)],
                    ))
                    .checked(self.save_layout)
                    .on_change(cx.listener(|this, checked: &bool, _, cx| {
                        this.save_layout = *checked;
                        cx.notify();
                    })),
            )
            .when(!summary.is_empty(), |d| {
                d.child(muted_xs(
                    summary.join(&t("library.filter.list_separator")).into(),
                    cx,
                ))
            })
            .child(modal_footer(
                None,
                vec![
                    close_modal_button("save-view-cancel", t("library.common.cancel")),
                    primary_btn(
                        "save-view-confirm",
                        t("library.views.save_confirm"),
                        cx.listener(|this, _, w, cx| this.save(w, cx)),
                    )
                    .with_disabled(result.is_err())
                    .into_any_element(),
                ],
                cx,
            ))
    }
}

pub fn open_save_view_dialog(window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| SaveViewDialog::new(window, cx));
    let focus = view.read(cx).name.clone();
    open_modal_focused(t("library.views.save_title"), 26.0, view, focus, window, cx);
}

pub struct ManageViewsDialog {
    model: Entity<ViewsModel>,
    editing: Option<(u64, Entity<InputState>)>,
    _subscriptions: Vec<Subscription>,
    _editing_subscription: Option<Subscription>,
}

impl ManageViewsDialog {
    fn new(cx: &mut Context<Self>) -> Self {
        let model = views::saved_views(cx);
        Self {
            _subscriptions: vec![cx.observe(&model, |_, _, cx| cx.notify())],
            model,
            editing: None,
            _editing_subscription: None,
        }
    }

    fn start_rename(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let name = self
            .model
            .read(cx)
            .views()
            .get(id)
            .map(|v| v.label())
            .unwrap_or_default();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name));
        input.update(cx, |s, cx| s.focus(window, cx));
        self._editing_subscription = Some(subscribe_enter(&input, window, cx, Self::commit_rename));
        self.editing = Some((id, input));
        cx.notify();
    }

    fn commit_rename(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Some((id, input)) = self.editing.clone() else {
            return;
        };
        let name = text(&input, cx);
        if self
            .model
            .update(cx, |m, cx| m.update(|v| v.rename(id, &name), cx))
            .is_ok()
        {
            (self.editing, self._editing_subscription) = (None, None);
        }
        cx.notify();
    }

    fn shift(&mut self, id: u64, by: isize, cx: &mut Context<Self>) {
        self.model
            .update(cx, |m, cx| m.update(|v| v.shift(id, by), cx));
    }

    fn make_smart(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.model.read(cx).views().get(id).cloned() else {
            return;
        };
        let (draft, rest) = crate::categories::smart_from_view(&view.label(), &view.filter);
        let left = rest.describe(&irori_ui::models(cx).library.read(cx).user);
        window.close_dialog(cx);
        crate::dialogs::smart::open_smart_category_editor(None, Some(draft), window, cx);
        if !left.is_empty() {
            window.push_notification(
                Notification::info(t_args(
                    "library.views.smart_left_out",
                    &[("criteria", &left.join(" · "))],
                )),
                cx,
            );
        }
    }

    fn render_row(
        &self,
        ix: usize,
        count: usize,
        id: u64,
        name: SharedString,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let base = h_flex()
            .id(SharedString::from(format!("view-{id}")))
            .w_full()
            .gap_2()
            .py_2()
            .border_b_1()
            .border_color(UiColors::of(cx).border);
        if let Some((_, input)) = self.editing.as_ref().filter(|(e, _)| *e == id) {
            let result = self
                .model
                .read(cx)
                .views()
                .validate_name(&text(input, cx), Some(id));
            return base.child(inline_rename_row(
                input,
                primary_btn(
                    "rename-view-save",
                    t("library.views.rename"),
                    cx.listener(|this, _, w, cx| this.commit_rename(w, cx)),
                )
                .with_disabled(result.is_err()),
                ghost_btn(
                    "rename-view-cancel",
                    t("library.common.cancel"),
                    cx.listener(|this, _, _, cx| {
                        (this.editing, this._editing_subscription) = (None, None);
                        cx.notify();
                    }),
                ),
                result.as_ref().err().map(|e| e.message()),
                cx,
            ));
        }
        base.justify_between()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .font_medium()
                    .truncate()
                    .child(name.clone()),
            )
            .child(
                h_flex()
                    .gap_1()
                    .flex_shrink_0()
                    .child(
                        icon_btn(
                            "view-up",
                            IconName::ChevronUp,
                            t_args("library.views.move_up", &[("name", &name)]),
                            cx.listener(move |this, _, _, cx| this.shift(id, -1, cx)),
                        )
                        .with_disabled(ix == 0),
                    )
                    .child(
                        icon_btn(
                            "view-down",
                            IconName::ChevronDown,
                            t_args("library.views.move_down", &[("name", &name)]),
                            cx.listener(move |this, _, _, cx| this.shift(id, 1, cx)),
                        )
                        .with_disabled(ix + 1 == count),
                    )
                    .child(icon_btn(
                        "view-smart",
                        IconName::Sparkles,
                        t_args("library.views.make_smart", &[("name", &name)]),
                        cx.listener(move |this, _, w, cx| this.make_smart(id, w, cx)),
                    ))
                    .child(icon_btn(
                        "view-rename",
                        IconName::Pencil,
                        t("library.views.rename"),
                        cx.listener(move |this, _, w, cx| this.start_rename(id, w, cx)),
                    ))
                    .child(icon_btn(
                        "view-delete",
                        IconName::Trash,
                        t("library.views.delete"),
                        cx.listener(move |_, _, w, cx| delete_view_with_undo(id, w, cx)),
                    )),
            )
    }
}

impl Render for ManageViewsDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows: Vec<(u64, SharedString)> = self
            .model
            .read(cx)
            .views()
            .views
            .iter()
            .map(|v| (v.id, v.label()))
            .collect();
        let count = rows.len();
        let items: Vec<_> = rows
            .into_iter()
            .enumerate()
            .map(|(ix, (id, name))| self.render_row(ix, count, id, name, cx))
            .collect();
        v_flex()
            .id("view-list")
            .max_h_96()
            .overflow_y_scroll()
            .when(count == 0, |d| {
                d.child(muted_sm(t("library.views.empty"), cx).py_4())
            })
            .children(items)
    }
}

pub fn open_manage_views_dialog(window: &mut Window, cx: &mut App) {
    let view = cx.new(ManageViewsDialog::new);
    open_modal(t("library.views.manage_title"), 30.0, view, window, cx);
}
