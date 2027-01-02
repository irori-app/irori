//! Explicitly assigned desktop shortcuts never fire through a dialog.
use super::*;
use gpui_kit::component::WindowExt as _;

pub(super) fn bind<A: gpui_kit::Action>(
    el: gpui_kit::Stateful<gpui_kit::Div>,
    slot: usize,
    cx: &Context<AppShell>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    el.on_action(cx.listener(move |_, _: &A, window, cx| {
        if window.has_active_dialog(cx)
            || !irori_extensions_ui::slot_host::desk_keys::invoke(slot, window, cx)
        {
            cx.propagate();
        }
    }))
}
pub(super) fn bind_all(
    mut el: gpui_kit::Stateful<gpui_kit::Div>,
    cx: &Context<AppShell>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    el = bind::<ExtensionFirst>(el, 0, cx);
    el = bind::<ExtensionSecond>(el, 1, cx);
    el = bind::<ExtensionThird>(el, 2, cx);
    el.on_key_down(cx.listener(|_, ev: &gpui_kit::KeyDownEvent, window, cx| {
        if window.has_active_dialog(cx)
            || !irori_extensions_ui::slot_host::desk_keys::invoke_declarative_key(
                &ev.keystroke,
                window,
                cx,
            )
        {
            cx.propagate();
        }
    }))
}
