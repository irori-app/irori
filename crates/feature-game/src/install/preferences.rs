//! Keep the pending install in memory only for a round trip through settings.
use super::*;
use gpui_kit::component::WindowExt as _;
use irori_ui::nav::{Route, navigate, navigator};
use std::{cell::Cell, rc::Rc};

pub(super) fn visit(
    sheet: Entity<InstallSheet>,
    destination: &'static str,
    window: &mut Window,
    cx: &mut App,
) {
    let nav = navigator(cx);
    let origin = nav.read(cx).current().clone();
    let mut draft = Some(sheet);
    let subscription = Rc::new(Cell::new(None));
    let stop = subscription.clone();
    subscription.set(Some(window.observe(&nav, cx, move |nav, w, cx| {
        let route = nav.read(cx).current();
        if matches!(route, Route::Settings(_)) {
            return;
        }
        let resume = *route == origin;
        stop.take();
        if let Some(sheet) = draft.take()
            && resume
            && !w.has_active_dialog(cx)
        {
            sheet.update(cx, |s, cx| {
                s.anticheat_ack = false;
                s.refresh_disk(w, cx);
                cx.notify();
            });
            super::show_sheet(sheet, w, cx);
        }
    })));
    window.close_dialog(cx);
    navigate(Route::Settings(destination.into()), cx);
}
