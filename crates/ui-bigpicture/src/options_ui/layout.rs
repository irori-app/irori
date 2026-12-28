//! Stateless layout controls for `PageView::Options`: footer hint bar,
//! rail/top-tab layout toggle button, and horizontal top tab strip.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Role,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_ui::gamepad::GamepadInput;
use irori_ui::i18n::t;

use crate::Colors;
use crate::glyphs::{active_kind, glyph};
use crate::row_helpers::bp_h_box;
use crate::types::OptionsTab;

/// Return `true` when `event` is an unmodified, non-repeat `L` press that
/// toggles the Options pane between the left rail and top tab strip.
pub fn is_layout_key(event: &KeyDownEvent) -> bool {
    !event.is_held
        && !event.keystroke.modifiers.modified()
        && event.keystroke.key.eq_ignore_ascii_case("l")
}

/// Callback dispatching a gamepad/footer hint input back to the host view.
pub type OptionsInputCallback = Rc<dyn Fn(GamepadInput, &mut Window, &mut App)>;

/// Callback toggling between the side rail and horizontal top tab strip.
pub type OptionsToggleCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Callback selecting an [`OptionsTab`] from the top tab strip.
pub type OptionsTabCallback = Rc<dyn Fn(OptionsTab, &mut Window, &mut App)>;

/// Render the bottom hint bar for `PageView::Options`.
pub fn render_options_footer(
    tab: OptionsTab,
    compact: bool,
    wide: bool,
    rail_focused: bool,
    c: Colors,
    on_input: OptionsInputCallback,
    cx: &App,
) -> AnyElement {
    let kind = active_kind(cx);
    let mut commands = vec![
        (GamepadInput::Confirm, t("bigpicture.hint.select")),
        (GamepadInput::Back, t("bigpicture.hint.back")),
    ];
    if tab.is_perf() {
        commands.push((GamepadInput::Alt, t("bigpicture.perf.reset")));
    }
    if wide {
        commands.push((GamepadInput::NextPage, t("bigpicture.hint.switch_tab")));
    }
    if wide || rail_focused {
        commands.push((GamepadInput::NextTrigger, t("bigpicture.editor.layout")));
    }
    h_flex()
        .w_full()
        .flex_shrink_0()
        .min_h(rems(if compact { 2.625 } else { 4.0 }))
        .gap_4()
        .flex_wrap()
        .border_t_1()
        .border_color(c.foreground.opacity(0.12))
        .children(
            commands
                .into_iter()
                .enumerate()
                .map(|(ix, (input, label))| {
                    let on_prev = on_input.clone();
                    let on_click = on_input.clone();
                    h_flex()
                        .id(("bp-opt-hint", ix))
                        .role(Role::Button)
                        .aria_label(label.clone())
                        .cursor_pointer()
                        .min_h(rems(2.0))
                        .gap_1p5()
                        .text_color(c.foreground.opacity(0.87))
                        .text_sm()
                        .font_bold()
                        .hover(|d| d.text_color(c.primary))
                        .when(input == GamepadInput::NextPage, |d| {
                            d.child(
                                h_flex()
                                    .id("bp-opt-prev-hint")
                                    .role(Role::Button)
                                    .aria_label(label.clone())
                                    .cursor_pointer()
                                    .min_h(rems(2.0))
                                    .child(glyph(GamepadInput::PrevPage, kind, c, cx))
                                    .on_click(move |_, window, cx| {
                                        cx.stop_propagation();
                                        on_prev(GamepadInput::PrevPage, window, cx);
                                    }),
                            )
                        })
                        .child(glyph(input, kind, c, cx))
                        .child(label)
                        .on_click(move |_, window, cx| on_click(input, window, cx))
                }),
        )
        .into_any_element()
}

/// Render the circular rail/top-tab layout toggle button with its `L` shortcut tooltip.
pub fn render_options_layout_button(
    horizontal: bool,
    c: Colors,
    on_toggle: OptionsToggleCallback,
) -> AnyElement {
    let icon = if horizontal {
        IconName::PanelLeft
    } else {
        IconName::PanelTop
    };
    let label = if horizontal {
        t("bigpicture.perf.vertical")
    } else {
        t("bigpicture.perf.horizontal")
    };
    let tooltip: SharedString = format!("{} · {label}", t("bigpicture.editor.layout")).into();
    h_flex()
        .id("bp-opt-layout")
        .role(Role::Button)
        .aria_label(tooltip.clone())
        .cursor_pointer()
        .flex_shrink_0()
        .size(rems(2.25))
        .mr_1()
        .justify_center()
        .rounded_full()
        .text_color(c.muted_foreground)
        .hover(|d| d.bg(c.primary.opacity(0.13)).text_color(c.primary))
        .child(Icon::new(icon).size(rems(1.25)))
        .tooltip(move |window, cx| irori_ui::tooltip::with_kbd(tooltip.clone(), "L", window, cx))
        .on_click(move |_, window, cx| on_toggle(window, cx))
        .into_any_element()
}

/// Render the horizontal top tab strip for `PageView::Options`.
pub fn render_options_top_tabs(
    tabs: Vec<OptionsTab>,
    active_tab: OptionsTab,
    focused: bool,
    width: f32,
    scroll: &ScrollHandle,
    c: Colors,
    on_select: OptionsTabCallback,
) -> AnyElement {
    // Keep all categories reachable on small screens and in long locales.
    let icons_only = width < 8.75 * tabs.len() as f32;
    let content = tabs.into_iter().map(|tab| {
        let active = tab == active_tab;
        let label = tab.label();
        let on_select = on_select.clone();
        h_flex()
            .id(SharedString::from(format!("bp-opt-top-{tab:?}")))
            .role(Role::Tab)
            .aria_label(label.clone())
            .aria_selected(active)
            .tooltip(move |window, cx| irori_ui::tooltip::plain(tab.label(), window, cx))
            .min_w(rems(2.4))
            .when(active, |d| d.flex_shrink_0())
            .cursor_pointer()
            .gap_1p5()
            .h(rems(2.75))
            .px_2()
            .rounded(rems(0.65))
            .font_bold()
            .text_color(c.muted_foreground)
            .border_2()
            .border_color(if active && focused {
                c.primary
            } else {
                gpui_kit::transparent_black()
            })
            .when(active, |d| {
                d.bg(c.primary.opacity(0.13)).text_color(c.primary)
            })
            .when(!active, |d| d.hover(|s| s.bg(c.foreground.opacity(0.07))))
            .child(
                Icon::new(if tab == OptionsTab::DisplayScaling {
                    IconName::Monitor
                } else {
                    tab.icon()
                })
                .size(rems(1.125))
                .flex_shrink_0(),
            )
            .when(!icons_only || active, |d| {
                d.child(
                    div()
                        .min_w_0()
                        .max_w(rems(15.0))
                        .text_size(rems(0.9375))
                        .truncate()
                        .child(label),
                )
            })
            .on_click(move |_, window, cx| on_select(tab, window, cx))
    });
    bp_h_box(1.0, c.popover, c.foreground.opacity(0.12))
        .flex_shrink_0()
        .gap_2()
        .p_2()
        .child(
            h_flex()
                .id("bp-opt-top-tabs")
                .role(Role::TabList)
                .track_scroll(scroll)
                .overflow_x_scroll()
                .flex_1()
                .min_w_0()
                .gap_1()
                .justify_between()
                .children(content),
        )
        .into_any_element()
}
