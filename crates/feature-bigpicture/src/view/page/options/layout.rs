//! Switch between the side rail and a horizontal tab strip without changing
//! the active section, game settings, or selected content row.

use crate::view::glyphs::{active_kind, glyph};
use crate::view::{BigPictureView, Colors, GamePage, OptionsFocus, OptionsTab, PageView};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_ui::gamepad::GamepadInput;
use irori_ui::i18n::t;
use irori_ui_bigpicture::row_helpers::{bp_h_box, slice_index};

fn is_layout_key(event: &KeyDownEvent) -> bool {
    !event.is_held
        && !event.keystroke.modifiers.modified()
        && event.keystroke.key.eq_ignore_ascii_case("l")
}

pub(super) fn horizontal_step(
    focus: OptionsFocus,
    horizontal: bool,
    input: GamepadInput,
) -> Option<isize> {
    if focus != OptionsFocus::Rail || !horizontal {
        return None;
    }
    match input {
        GamepadInput::Left => Some(-1),
        GamepadInput::Right => Some(1),
        _ => None,
    }
}

impl BigPictureView {
    pub(super) fn options_footer(
        &self,
        tab: OptionsTab,
        compact: bool,
        wide: bool,
        c: Colors,
        cx: &mut Context<Self>,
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
        if wide
            || self
                .page
                .as_ref()
                .is_some_and(|p| p.opt_focus == OptionsFocus::Rail)
        {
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
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.on_input(GamepadInput::PrevPage, window, cx);
                                        })),
                                )
                            })
                            .child(glyph(input, kind, c, cx))
                            .child(label)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.on_input(input, window, cx)
                            }))
                    }),
            )
            .into_any_element()
    }

    pub(crate) fn on_options_layout_key(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if is_layout_key(event)
            && self.intro.is_none()
            && self.overlay.is_none()
            && self.active_osk().is_none()
            && !self.log_filter.editing
            && self
                .page
                .as_ref()
                .is_some_and(|p| p.view == PageView::Options && p.screenshot_lightbox.is_none())
        {
            self.toggle_options_layout(cx);
            cx.stop_propagation();
        }
    }

    pub(super) fn toggle_options_layout(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.page.as_ref() else {
            return;
        };
        let ix = slice_index(&self.visible_options_tabs(&page.id, cx), &page.opt_tab);
        if let Some(page) = self.page.as_mut() {
            page.opt_horizontal = !page.opt_horizontal;
            page.opt_rail_scroll.set_offset(Default::default());
            page.opt_rail_scroll.scroll_to_item(ix);
            page.opt_scroll.scroll_to_item(page.opt_ix);
        }
        cx.notify();
    }

    pub(super) fn options_layout_button(&self, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        let horizontal = self.page.as_ref().is_some_and(|p| p.opt_horizontal);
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
            .tooltip(move |window, cx| {
                irori_ui::tooltip::with_kbd(tooltip.clone(), "L", window, cx)
            })
            .on_click(cx.listener(|this, _, window, cx| {
                this.toggle_options_layout(cx);
                this.focus.focus(window, cx);
            }))
            .into_any_element()
    }

    pub(super) fn options_top_tabs(
        &self,
        page: &GamePage,
        width: f32,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focused = self.overlay.is_none() && page.opt_focus == OptionsFocus::Rail;
        let tabs = self.visible_options_tabs(&page.id, cx);
        // Keep all categories reachable on small screens and in long locales.
        let icons_only = width < 8.75 * tabs.len() as f32;
        let content = tabs.into_iter().map(|tab| {
            let active = tab == page.opt_tab;
            let label = tab.label();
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
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_options_tab(tab, cx);
                    if let Some(p) = this.page.as_mut() {
                        p.opt_focus = OptionsFocus::Content;
                    }
                    this.focus.focus(window, cx);
                }))
        });
        bp_h_box(1.0, c.popover, c.foreground.opacity(0.12))
            .flex_shrink_0()
            .gap_2()
            .p_2()
            .child(
                h_flex()
                    .id("bp-opt-top-tabs")
                    .role(Role::TabList)
                    .track_scroll(&page.opt_rail_scroll)
                    .overflow_x_scroll()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .justify_between()
                    .children(content),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::Keystroke;

    #[test]
    fn layout_shortcut_ignores_repeat_and_modified_keys() {
        let event = |key, is_held| KeyDownEvent {
            keystroke: Keystroke::parse(key).expect("valid keystroke"),
            is_held,
            prefer_character_input: false,
        };
        assert!(is_layout_key(&event("l", false)));
        assert!(!is_layout_key(&event("l", true)));
        assert!(!is_layout_key(&event("ctrl-l", false)));
        assert!(!is_layout_key(&event("f24", false)));
    }

    #[test]
    fn arrows_change_categories_only_when_top_tabs_own_focus() {
        use GamepadInput::{Confirm, Left, Right};
        use OptionsFocus::{Content, Rail};
        assert_eq!(horizontal_step(Rail, true, Left), Some(-1));
        assert_eq!(horizontal_step(Rail, true, Right), Some(1));
        assert_eq!(horizontal_step(Rail, true, Confirm), None);
        for key in [Left, Right] {
            assert_eq!(horizontal_step(Rail, false, key), None);
            assert_eq!(horizontal_step(Content, true, key), None);
            assert_eq!(horizontal_step(Content, false, key), None);
        }
    }
}
