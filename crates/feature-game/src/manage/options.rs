//! Keyboard and mouse controls for uninstall options.
use super::*;

type ChangeHandler = fn(&mut UninstallOptions, bool);
impl UninstallOptions {
    pub(super) fn checkbox_renderer(
        window: &mut Window,
        port: bool,
        colors: UiColors,
    ) -> impl FnMut(
        &'static str,
        SharedString,
        SharedString,
        bool,
        bool,
        ChangeHandler,
        &mut Context<Self>,
    ) -> AnyElement
    + '_ {
        move |id: &'static str,
              label: SharedString,
              help: SharedString,
              checked: bool,
              disabled: bool,
              on_change: ChangeHandler,
              cx: &mut Context<Self>|
              -> AnyElement {
            if port {
                let tone = if id == "uninstall-remove-user-data" {
                    colors.danger
                } else {
                    colors.primary
                };
                let focus = window
                    .use_keyed_state(id, cx, |_, cx| cx.focus_handle())
                    .read(cx)
                    .clone();
                let keyboard_focus =
                    !disabled && window.last_input_was_keyboard() && focus.is_focused(window);
                let indicator = div()
                    .flex_shrink_0()
                    .size(rems(1.12))
                    .rounded(rems(0.4))
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_1()
                    .border_color(if checked {
                        tone
                    } else {
                        colors.muted.opacity(0.65)
                    })
                    .when(keyboard_focus, |mark| {
                        mark.border_2().border_color(colors.fg)
                    })
                    .bg(if checked { tone } else { colors.bg })
                    .when(checked, |mark| {
                        mark.child(Icon::new(IconName::Check).small().text_color(colors.bg))
                    });
                return v_flex()
                    .px_4()
                    .py_2p5()
                    .gap_1()
                    .rounded(rems(0.8))
                    .border_1()
                    .bg(colors.secondary)
                    .border_color(colors.hairline)
                    .child(
                        gpui_kit::base::Checkbox::new(id)
                            .track_focus(&focus)
                            .debug_selector(move || id.to_owned())
                            .accessibility_label(label.clone())
                            .checked(checked)
                            .disabled(disabled)
                            .flex()
                            .items_start()
                            .gap_2()
                            .rounded(rems(0.5))
                            .when(disabled, |el| el.opacity(0.55))
                            .when(!disabled, |el| el.cursor_pointer())
                            .child(indicator)
                            .child(div().flex_1().min_w_0().child(label))
                            .on_change({
                                let target = cx.entity().downgrade();
                                move |state, _, _, cx| {
                                    target
                                        .update(cx, |this, cx| {
                                            on_change(
                                                this,
                                                matches!(
                                                    state,
                                                    gpui_kit::base::CheckboxState::Checked
                                                ),
                                            );
                                            cx.notify();
                                        })
                                        .ok();
                                }
                            }),
                    )
                    .child(muted_xs(help, cx).pl(rems(1.62)))
                    .into_any_element();
            }
            v_flex()
                .px_4()
                .py_3()
                .gap_1()
                .child(
                    Checkbox::new(id)
                        .label(label)
                        .checked(checked)
                        .disabled(disabled)
                        .on_change(cx.listener(move |this, v: &bool, _, cx| {
                            on_change(this, *v);
                            cx.notify();
                        })),
                )
                .child(muted_xs(help, cx).pl_6())
                .into_any_element()
        }
    }
}
