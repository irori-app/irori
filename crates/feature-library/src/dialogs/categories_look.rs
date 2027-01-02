//! Shared colour-wheel and icon-picker popover controllers for
//! [`super::categories::CategoriesDialog`], enabling colour and 64-icon
//! customization for both manual and smart categories.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Selectable, Sizable as _};
use gpui_kit::{
    Anchor, AnyElement, App, AppContext as _, Context, Entity, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, RenderOnce, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, rems,
};
use irori_services::CategoryRef;
use irori_services::smart_categories::format_hex_colour;
use irori_ui::categories::{CategoryEntry, CategoryIcon};
use irori_ui::components::{
    ColorWheel, ColorWheelPick, ColorWheelReset, ColorWheelTarget, standard_color_wheel_labels,
};
use irori_ui::i18n::t;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::icon_halo_for;

use super::collection_look::{IconPickerPopover, collection_quick_swatches, initial_wheel_hex};

#[derive(IntoElement)]
struct IconHaloTrigger {
    id: SharedString,
    glyph: CategoryIcon,
    tone: Hsla,
    tooltip: SharedString,
    selected: bool,
}

impl Selectable for IconHaloTrigger {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl RenderOnce for IconHaloTrigger {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let tip = self.tooltip;
        let tone = self.tone;
        div()
            .id(self.id)
            .keyboard_focusable(cx)
            .cursor_pointer()
            .rounded_full()
            .border_1()
            .border_color(if self.selected {
                tone.opacity(0.65)
            } else {
                gpui_kit::transparent_black()
            })
            .hover(move |s| s.border_color(tone.opacity(0.45)))
            .tooltip(move |w, cx| irori_ui::tooltip::plain(tip.clone(), w, cx))
            .child(icon_halo_for(self.glyph.into_icon(), tone, rems(1.6), cx))
    }
}

/// Holds the single reusable [`ColorWheel`] and [`IconPickerPopover`] entities
/// shared across every row in [`super::categories::CategoriesDialog`].
pub(super) struct CategoriesLookPickers {
    color_wheel: Entity<ColorWheel>,
    open_colour_for: Option<CategoryRef>,
    colour_target: Rc<RefCell<Option<CategoryRef>>>,
    preview_colour: Option<(CategoryRef, Option<String>)>,
    icon_picker: Entity<IconPickerPopover>,
    open_icon_for: Option<CategoryRef>,
    icon_target: Rc<RefCell<Option<CategoryRef>>>,
}

impl CategoriesLookPickers {
    pub(super) fn new<V: 'static>(
        get: fn(&mut V) -> &mut Self,
        set_colour: fn(&CategoryRef, Option<String>, &App),
        set_icon: fn(&CategoryRef, Option<String>, &App),
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let colour_target: Rc<RefCell<Option<CategoryRef>>> = Rc::new(RefCell::new(None));
        let (target_for_cb, weak_self) = (Rc::clone(&colour_target), cx.entity().downgrade());
        let (fallback_hex, swatches) = (initial_wheel_hex(None, cx), collection_quick_swatches(cx));
        let color_wheel = cx.new(|cx| {
            ColorWheel::new(
                ColorWheelTarget {
                    hex: &fallback_hex,
                    fallback_hex: &fallback_hex,
                    reset: ColorWheelReset::Clear { has_value: false },
                    pair_hex: None,
                },
                standard_color_wheel_labels(
                    t("library.categories.colour"),
                    t("ui.category.colour.none"),
                ),
                swatches,
                irori_ui::components::color_wheel::wheel_image(),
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
                    if let Err(e) = weak_self.update(cx, |this, cx| {
                        let pickers = get(this);
                        if released {
                            pickers.preview_colour = None;
                            if close {
                                pickers.open_colour_for = None;
                            }
                            set_colour(&category, next_colour.clone(), cx);
                        } else {
                            pickers.preview_colour = Some((category.clone(), next_colour.clone()));
                        }
                        cx.notify();
                    }) {
                        tracing::debug!("categories dialog closed before colour pick: {e:#}");
                    }
                },
                window,
                cx,
            )
        });

        let icon_target: Rc<RefCell<Option<CategoryRef>>> = Rc::new(RefCell::new(None));
        let (icon_target_cb, weak_icon) = (Rc::clone(&icon_target), cx.entity().downgrade());
        let icon_picker = cx.new(|cx| {
            IconPickerPopover::new(
                None,
                None,
                move |slug, _, cx| {
                    let Some(category) = icon_target_cb.borrow().clone() else {
                        return;
                    };
                    if let Err(e) = weak_icon.update(cx, |this, cx| {
                        get(this).open_icon_for = None;
                        set_icon(&category, Some(slug), cx);
                        cx.notify();
                    }) {
                        tracing::debug!("categories dialog closed before icon pick: {e:#}");
                    }
                },
                window,
                cx,
            )
        });

        Self {
            color_wheel,
            open_colour_for: None,
            colour_target,
            preview_colour: None,
            icon_picker,
            open_icon_for: None,
            icon_target,
        }
    }

    pub(super) fn shown_colour<'a>(&'a self, entry: &'a CategoryEntry) -> Option<&'a str> {
        self.preview_colour
            .as_ref()
            .filter(|(cat, _)| *cat == entry.category)
            .map_or(entry.colour.as_deref(), |(_, col)| col.as_deref())
    }

    fn on_colour_change<V: 'static>(
        &mut self,
        category: CategoryRef,
        name: String,
        current: Option<String>,
        open: bool,
        window: &mut Window,
        cx: &mut Context<V>,
    ) {
        if open {
            self.open_icon_for = None;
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
                    ColorWheelTarget {
                        hex: &initial_hex,
                        fallback_hex: &fallback_hex,
                        reset: ColorWheelReset::Clear {
                            has_value: current.is_some(),
                        },
                        pair_hex: None,
                    },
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

    fn on_icon_change<V: 'static>(
        &mut self,
        category: CategoryRef,
        current_icon: Option<String>,
        current_colour: Option<String>,
        open: bool,
        window: &mut Window,
        cx: &mut Context<V>,
    ) {
        if open {
            self.open_colour_for = None;
            self.open_icon_for = Some(category.clone());
            *self.icon_target.borrow_mut() = Some(category);
            self.icon_picker.update(cx, |p, cx| {
                p.clear_search(window, cx);
                p.sync(current_icon.as_deref(), current_colour, cx);
            });
        } else if self.open_icon_for.as_ref() == Some(&category) {
            self.open_icon_for = None;
        }
        cx.notify();
    }

    pub(super) fn render_colour_popover<V: 'static>(
        &self,
        get: fn(&mut V) -> &mut Self,
        entry: &CategoryEntry,
        row_key: &str,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let is_open = self.open_colour_for.as_ref() == Some(&entry.category);
        let wheel = self.color_wheel.clone();
        let colour_cat = entry.category.clone();
        let colour_name = entry.name.clone();
        let current = entry.colour.clone();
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
            get(this).on_colour_change(
                colour_cat.clone(),
                colour_name.clone(),
                current.clone(),
                *open,
                w,
                cx,
            );
        }))
        .content(move |_, _, cx| irori_ui::surface::popover_frame(wheel.clone(), cx))
        .into_any_element()
    }

    pub(super) fn render_icon_trigger<V: 'static>(
        &self,
        get: fn(&mut V) -> &mut Self,
        entry: &CategoryEntry,
        tone: gpui_kit::Hsla,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let row_key = match &entry.category {
            CategoryRef::Manual(n) => format!("m-{n}"),
            CategoryRef::Smart(id) => format!("s-{id}"),
        };
        let is_open = self.open_icon_for.as_ref() == Some(&entry.category);
        let picker = self.icon_picker.clone();
        let icon_cat = entry.category.clone();
        let current_icon = entry.icon.clone();
        let current_colour = entry.colour.clone();
        let glyph = irori_ui::categories::icon_for(&entry.category, entry.icon.as_deref());
        let tip = t("library.collection.icon");
        Popover::new(SharedString::from(format!(
            "category-icon-popover-{row_key}"
        )))
        .appearance(false)
        .anchor(Anchor::BottomLeft)
        .open(is_open)
        .trigger(IconHaloTrigger {
            id: SharedString::from(format!("category-icon-btn-{row_key}")),
            glyph,
            tone,
            tooltip: tip,
            selected: is_open,
        })
        .on_open_change(cx.listener(move |this, open: &bool, w, cx| {
            get(this).on_icon_change(
                icon_cat.clone(),
                current_icon.clone(),
                current_colour.clone(),
                *open,
                w,
                cx,
            );
        }))
        .content(move |_, _, cx| irori_ui::surface::popover_frame(picker.clone(), cx))
        .into_any_element()
    }
}
