//! Modal draft. Discarding the dialog never touches the live Library.
use super::{Key, LibraryToolbar, catalog, t};
use gpui_kit::{
    App, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    assets::IconName as I,
    component::{
        ActiveTheme as _, Icon, Sizable as _, WindowExt as _, h_flex, tooltip::Tooltip, v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    rems,
};
use irori_settings_schema::settings::Placement;
use irori_ui::{
    components::{CapsuleBtn, CapsuleBtnExt as _, clamped_modal_width, modal_footer},
    style::KeyboardFocusable as _,
};
use std::collections::HashMap;

#[derive(Clone)]
struct Drag(usize, SharedString);
impl Render for Drag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .rounded_full()
            .bg(cx.theme().secondary)
            .child(self.1.clone())
    }
}
struct Editor {
    slots: Vec<Placement>,
    labels: HashMap<Key, (I, SharedString)>,
    active: usize,
    dirty: bool,
    reset: bool,
}
pub fn open(w: &mut Window, cx: &mut App) {
    let controls = catalog(cx);
    let slots = irori_ui::models(cx)
        .settings
        .read(cx)
        .app
        .ui
        .library_toolbar
        .arrange(controls.clone())
        .into_iter()
        .map(|(p, _)| p)
        .collect();
    let editor = cx.new(|_| Editor {
        slots,
        labels: controls.into_iter().collect(),
        active: 0,
        dirty: false,
        reset: false,
    });
    irori_ui::native::dialog(w, cx, move |d, w, cx| {
        let owner = editor.clone();
        let reset = editor.clone();
        let foot = modal_footer(
            None,
            vec![
                CapsuleBtn::ghost("bar-reset", t("ui.studio.library.reset"))
                    .debug("bar-reset")
                    .on_press(move |_, _, cx| {
                        reset.update(cx, |ed, cx| {
                            ed.slots = catalog(cx)
                                .into_iter()
                                .filter(|(k, _)| ed.labels.contains_key(k))
                                .map(|(k, _)| Placement::new(k))
                                .collect();
                            ed.active = 0;
                            ed.dirty = false;
                            ed.reset = true;
                            cx.notify();
                        })
                    })
                    .into_any_element(),
                CapsuleBtn::ghost("bar-cancel", t("settings.common.cancel"))
                    .debug("bar-cancel")
                    .on_press(|_, w, cx| w.close_dialog(cx))
                    .into_any_element(),
                CapsuleBtn::primary("bar-apply", t("settings.addons.action.apply"))
                    .debug("bar-apply")
                    .on_press(move |_, w, cx| {
                        let draft = owner.read(cx);
                        if draft.dirty {
                            save(LibraryToolbar(draft.slots.clone().into()), cx);
                        } else if draft.reset {
                            save(LibraryToolbar::default(), cx);
                        }
                        w.close_dialog(cx)
                    })
                    .into_any_element(),
            ],
            cx,
        );
        d.title(t("ui.studio.library.title"))
            .overlay_closable(false)
            .w(clamped_modal_width(63., w))
            .child(editor.clone())
            .footer(foot)
    });
}
fn save(layout: LibraryToolbar, cx: &App) {
    irori_ui::state::enqueue_blocking(cx, move |b| {
        b.settings.update_app(|s| s.ui.library_toolbar = layout)
    });
}
impl Editor {
    fn move_to(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        LibraryToolbar::move_to(&mut self.slots, from, to);
        self.active = to;
        self.dirty = true;
        cx.notify();
    }
    fn move_row(&mut self, i: usize, row: u8, cx: &mut Context<Self>) {
        let mut slot = self.slots.remove(i);
        slot.row = row;
        let index = self.slots.partition_point(|s| s.row <= row);
        self.slots.insert(index, slot);
        self.active = index;
        self.dirty = true;
        cx.notify()
    }
    fn chip(&self, i: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = &self.slots[i];
        let (icon, label) = self.labels[&p.key].clone();
        let accent = cx.theme().primary;
        let active = i == self.active;
        let bg = cx.theme().secondary;
        let show = p.show_text();
        h_flex()
            .id(("bar-slot", i))
            .debug_selector(move || format!("bar-slot-{i}"))
            .keyboard_focusable(cx)
            .role(gpui_kit::Role::Button)
            .aria_label(label.clone())
            .items_center()
            .justify_center()
            .gap_1p5()
            .px_2()
            .rounded_full()
            .border_1()
            .border_color(if active { accent } else { cx.theme().border })
            .bg(if active { accent.opacity(0.16) } else { bg })
            .when(active, |el| el.text_color(accent))
            .hover(move |s| s.border_color(accent))
            .when(p.hidden, |el| el.opacity(0.45))
            .cursor_pointer()
            .h(rems(p.height_rem().unwrap_or(2.)))
            .max_w_full()
            .overflow_hidden()
            .when_some(p.width_rem(), |el, width| el.w(rems(width)))
            .child(Icon::new(icon).small().flex_shrink_0())
            .when(show, |el| {
                el.child(div().truncate().min_w_0().child(label.clone()))
            })
            .on_click(cx.listener(move |ed, _, _, cx| {
                ed.active = i;
                cx.notify()
            }))
            .on_drag(Drag(i, label.clone()), |v, _, _, cx| cx.new(|_| v.clone()))
            .drag_over::<Drag>(move |s, _, _, _| s.bg(accent.opacity(0.28)))
            .on_drop(cx.listener(move |ed, d: &Drag, _, cx| {
                cx.stop_propagation();
                ed.move_to(d.0, i, cx)
            }))
            .tooltip(move |w, cx| Tooltip::new(label.clone()).build(w, cx))
    }
    fn stepper(&self, horizontal: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = &self.slots[self.active];
        let (label, value, less, more) = if horizontal {
            (
                "ui.studio.library.width",
                p.width_rem(),
                "bar-narrow",
                "bar-wide",
            )
        } else {
            (
                "ui.studio.library.height",
                p.height_rem(),
                "bar-short",
                "bar-tall",
            )
        };
        let button = |id, icon, delta| {
            let mut next = p.clone();
            next.resize(horizontal, delta);
            CapsuleBtn::icon_only(
                id,
                icon,
                t(if delta > 0 {
                    "settings.stepper.increase"
                } else {
                    "settings.stepper.decrease"
                }),
            )
            .debug(id)
            .off(next == *p)
            .on_press(cx.listener(move |ed, _, _, cx| {
                ed.slots[ed.active].resize(horizontal, delta);
                ed.dirty = true;
                cx.notify()
            }))
        };
        h_flex()
            .gap_1()
            .child(t(label))
            .child(button(less, I::Minus, -1))
            .child(
                div()
                    .text_center()
                    .w(rems(5.))
                    .child(value.map_or_else(|| t("ui.media.auto"), |v| format!("{v} rem").into())),
            )
            .child(button(more, I::Plus, 1))
    }
}
impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let i = self.active;
        let p = &self.slots[i];
        let (icon, label) = self.labels[&p.key].clone();
        let mut moves = h_flex().gap_1();
        for (id, title, icon, dx, dy) in [
            ("bar-left", "ui.studio.library.left", I::ChevronLeft, -1, 0),
            (
                "bar-right",
                "ui.studio.library.right",
                I::ChevronRight,
                1,
                0,
            ),
            ("bar-up", "ui.studio.library.up", I::ChevronUp, 0, -1),
            ("bar-down", "ui.studio.library.down", I::ChevronDown, 0, 1),
        ] {
            let to = i.saturating_add_signed(dx);
            let row = p.row.saturating_add_signed(dy).min(2);
            let disabled = if dx == 0 {
                row == p.row
            } else {
                to == i || self.slots.get(to).is_none_or(|s| s.row != p.row)
            };
            moves = moves.child(
                CapsuleBtn::icon_only(id, icon, t(title))
                    .debug(id)
                    .off(disabled)
                    .on_press(cx.listener(move |ed, _, _, cx| {
                        if dx != 0 {
                            ed.move_to(i, to, cx);
                            return;
                        }
                        ed.move_row(i, row, cx);
                    })),
            );
        }
        let mut preview = v_flex()
            .id("bar-preview")
            .h(rems(14.))
            .overflow_y_scroll()
            .gap_2();
        for row in 0..3 {
            let mut line = h_flex()
                .id(("bar-row", usize::from(row)))
                .drag_over::<Drag>(|s, _, _, cx| s.bg(cx.theme().primary.opacity(0.12)))
                .on_drop(cx.listener(move |ed, d: &Drag, _, cx| ed.move_row(d.0, row, cx)))
                .flex_wrap()
                .gap_1p5()
                .flex_shrink_0()
                .items_center()
                .p_2()
                .rounded_lg()
                .bg(cx.theme().muted.opacity(0.5));
            for (index, _) in self.slots.iter().enumerate().filter(|(_, p)| p.row == row) {
                line = line.child(self.chip(index, cx));
            }
            preview = preview.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .flex_shrink_0()
                    .child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .child((row + 1).to_string()),
                    )
                    .child(line.flex_1().min_w_0().min_h(rems(3.))),
            );
        }
        v_flex()
            .text_sm()
            .gap_3()
            .child(
                div()
                    .whitespace_normal()
                    .text_color(cx.theme().muted_foreground)
                    .child(t("ui.studio.library.hint")),
            )
            .child(preview)
            .child(
                h_flex()
                    .gap_2()
                    .child(Icon::new(icon).small())
                    .child(div().flex_1().min_w_0().truncate().child(label))
                    .child(
                        CapsuleBtn::outline(
                            "bar-visibility",
                            t(if p.hidden {
                                "library.filters.hidden.show"
                            } else {
                                "library.filters.hidden.hide"
                            }),
                        )
                        .debug("bar-visibility")
                        .on_press(cx.listener(|ed, _, _, cx| {
                            let p = &mut ed.slots[ed.active];
                            p.hidden = !p.hidden;
                            ed.dirty = true;
                            cx.notify()
                        })),
                    )
                    .when(!matches!(p.key, Key::Selection | Key::Clock), |el| {
                        el.child(
                            CapsuleBtn::outline(
                                "bar-caption",
                                if p.show_text() {
                                    t("addons.shelf.icons")
                                } else {
                                    t("addons.scene.block.library.edit.field.title")
                                },
                            )
                            .debug("bar-caption")
                            .on_press(cx.listener(|ed, _, _, cx| {
                                let p = &mut ed.slots[ed.active];
                                p.caption = Some(!p.show_text());
                                ed.dirty = true;
                                cx.notify()
                            })),
                        )
                    })
                    .child(moves),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_3()
                    .justify_between()
                    .child(self.stepper(true, cx))
                    .child(self.stepper(false, cx))
                    .child(
                        CapsuleBtn::ghost("bar-auto", t("ui.media.auto"))
                            .debug("bar-auto")
                            .on_press(cx.listener(|ed, _, _, cx| {
                                let slot = &mut ed.slots[ed.active];
                                slot.width = None;
                                slot.height = None;
                                ed.dirty = true;
                                cx.notify()
                            })),
                    ),
            )
    }
}
