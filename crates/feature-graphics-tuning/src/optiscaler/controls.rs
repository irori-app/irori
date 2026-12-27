//! Compact controls shared by the setup and the three OptiScaler editors.
use super::*;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::{Div, Hsla, InteractiveElement as _, StatefulInteractiveElement as _};
use irori_ui::style::{ICON_CONTRAST, legible};
use std::rc::Rc;

/// Build menu items only on open. The current option is read directly from the
/// draft so a reset, language change or discard cannot leave stale labels.
pub(super) fn picker(
    id: &'static str,
    options: impl IntoIterator<Item = SegmentedOption>,
    busy: bool,
) -> AnyElement {
    let choices = Rc::new(options.into_iter().collect::<Vec<_>>());
    let label = choices
        .iter()
        .find(|o| o.selected)
        .or_else(|| choices.first())
        .map(|o| o.label.clone())
        .unwrap_or_default();
    Button::new(id)
        .debug_selector(move || id.to_string())
        .small()
        .outline()
        .min_h(rems(2.))
        .min_w(rems(6.35))
        .disabled(busy)
        .label(label)
        .dropdown_caret(true)
        .dropdown_menu(move |mut menu, _, _| {
            for (index, option) in choices.iter().enumerate() {
                let options = choices.clone();
                menu = menu.item(
                    PopupMenuItem::new(option.label.clone())
                        .checked(option.selected)
                        .disabled(busy)
                        .on_click(move |event, w, cx| {
                            if let Some(choice) = options.get(index) {
                                (choice.on_click)(event, w, cx);
                            }
                        }),
                );
            }
            menu
        })
        .into_any_element()
}

pub(super) fn row(
    id: &'static str,
    label: SharedString,
    hint: Option<SharedString>,
    tip: SharedString,
    control: AnyElement,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let text = v_flex()
        .id(id)
        .min_w_0()
        .flex_1()
        .flex_basis(rems(6.5))
        .gap_0p5()
        .tooltip(move |w, cx| irori_ui::tooltip::plain(tip.clone(), w, cx))
        .child(div().text_size(rems(0.8125)).font_semibold().child(label))
        .when_some(hint, |d, hint| {
            d.child(div().text_size(rems(0.735)).text_color(c.muted).child(hint))
        });
    h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_2()
        .min_h(rems(3.33))
        .px_4()
        .py_3()
        .child(text)
        .child(div().max_w_full().child(control))
        .into_any_element()
}

pub(super) fn header(icon: IconName, label: SharedString, tone: Hsla, cx: &App) -> Div {
    let c = UiColors::of(cx);
    let ink = legible(tone, &[c.bg, c.secondary], ICON_CONTRAST, cx);
    h_flex()
        .w_full()
        .min_w_0()
        .min_h(rems(3.55))
        .items_center()
        .px_4()
        .py_3()
        .gap_2p5()
        .child(
            h_flex()
                .size(rems(1.9))
                .rounded(rems(0.55))
                .bg(tone.opacity(0.11))
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .child(Icon::new(icon).text_color(ink)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(rems(0.94))
                .font_semibold()
                .child(label),
        )
}
