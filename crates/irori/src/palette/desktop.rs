use gpui_kit::{App, Pixels, Window, px};
use irori_core::settings::widgets::*;
use std::sync::Arc;
pub(crate) fn panel(cx: &App) -> Option<Arc<Panel>> {
    let settings = &cx
        .try_global::<irori_ui::Models>()?
        .settings
        .read(cx)
        .app
        .ui;
    if irori_ui::backend(cx).boot_guard.is_suppressed() {
        return None;
    }
    settings.library_widgets.clone().or_else(|| {
        irori_ui::pack_theme::scene::desktop("desktop.library", cx)
            .filter(|(_, p)| p.layout)
            .and_then(|(s, _)| s.widgets.clone())
    })
}
pub(crate) fn search(cx: &App) -> Search {
    panel(cx).map(|p| p.desk.search).unwrap_or_default()
}
pub(super) fn body(w: &Window, cx: &App) -> Pixels {
    let r = w.rem_size();
    let h = irori_ui::style::visible_size(w).height;
    let lines = search(cx).lines;
    let target = if lines == 0 {
        (h - r * 10.).clamp(r * 20., r * 28.)
    } else {
        r * f32::from(lines)
    };
    target.min((h - r * 7.).max(r * 8.))
}
pub(super) fn geometry(w: &Window, cx: &App) -> (Pixels, Pixels, Option<Pixels>) {
    let p = search(cx);
    let r = w.rem_size();
    let v = irori_ui::style::visible_size(w);
    let width = if p.results == 0 {
        super::view::width(w)
    } else {
        r * f32::from(p.results)
    };
    let width = width.min((v.width - r * 2.).max(r));
    let dx = ((v.width - width) * 0.5 - r).max(px(0.));
    let dy = (v.height - body(w, cx) - r * 5.).max(r);
    use Anchor::*;
    let x = match p.anchor {
        Left => -dx,
        Right => dx,
        _ => px(0.),
    };
    let y = match p.anchor {
        Auto => None,
        Top => Some(r),
        Bottom => Some(dy),
        _ => Some(dy * 0.5),
    };
    (width, x, y)
}
