//! Size the read-only and editing canvases from the visible dialog.
use super::*;
pub(super) struct Fit {
    pub(super) rem: f32,
    pub(super) limit: f32,
    pub(super) display_only: bool,
    pub(super) actual: bool,
    pub(super) reveal: bool,
    pub(super) target_scale: f32,
    pub(super) scale: f32,
}

pub(super) fn fit(s: &State, w: &Window, viewport: Viewport, usable: f32, plan_height: f32) -> Fit {
    let ws = &s.work;
    let rem = f32::from(w.rem_size());
    let size = irori_ui::style::visible_size(w);
    let width = f32::from(size.width) / rem;
    let display_only = s.trying || s.pane == Page::Looks;
    let expanded = ws.expanded && !display_only;
    let wide = !expanded && !display_only && width >= compact::WIDE_REM && ws.area(w).is_none();
    let available = (width - 7.).clamp(12., 62.) - if wide { 21.75 } else { 0. };
    let reserved = if expanded {
        13.
    } else if s.trying {
        17.
    } else if s.pane == Page::Looks {
        24.5
    } else if ws.advanced {
        20.
    } else {
        17.
    };
    let limit = (f32::from(size.height) / rem - reserved).clamp(
        9.,
        if expanded {
            42.
        } else if s.trying {
            27.
        } else if wide {
            24.
        } else if s.pane == Page::Looks {
            20.
        } else {
            16.
        },
    );
    let actual = !display_only && ws.actual_size && ws.pane == Pane::Preview;
    let reveal = ws.reveal.take();
    let target_scale = viewport.rem_px * viewport.zoom / rem;
    let scale = if actual {
        target_scale
    } else {
        (available / usable)
            .min(1.)
            .min(limit / plan_height.max(1.))
    };

    Fit {
        rem,
        limit,
        display_only,
        actual,
        reveal,
        target_scale,
        scale,
    }
}
