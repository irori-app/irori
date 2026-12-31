//! Protected modal boundaries. These builders accept only the application-owned
//! GPUI content. They have no layout, animation or extension callback input.
use gpui_kit::component::{
    WindowExt as _,
    dialog::{AlertDialog, Dialog, DialogEntrance},
    sheet::Sheet,
};
use gpui_kit::{App, Window};

pub fn dialog(
    window: &mut Window,
    cx: &mut App,
    build: impl Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static,
) {
    // All protected dialogs use the native desktop entrance. Builders can opt out.
    window.open_dialog(cx, move |dialog, window, cx| {
        build(dialog.entrance(DialogEntrance::FadeSlide), window, cx)
    });
}

pub fn alert(
    window: &mut Window,
    cx: &mut App,
    build: impl Fn(AlertDialog, &mut Window, &mut App) -> AlertDialog + 'static,
) {
    window.open_alert_dialog(cx, build);
}

pub fn sheet(
    window: &mut Window,
    cx: &mut App,
    build: impl Fn(Sheet, &mut Window, &mut App) -> Sheet + 'static,
) {
    window.open_sheet(cx, build);
}
