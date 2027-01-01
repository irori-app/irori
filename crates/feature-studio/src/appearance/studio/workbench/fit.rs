//! Size the read-only and editing canvases from the visible dialog.
use super::*;
pub(super) const LOOKS: f32 = 18.;
pub(in super::super) const FIELDS: f32 = 25.;
pub(in super::super) fn side_by_side(w: &Window) -> bool {
    crate::host::style::visible_size(w).width / w.rem_size() >= 63.
}
use irori_packs::share::studio::editing::STUDIO_GUTTER as GUTTER;
pub(super) use irori_packs::share::studio::editing::StudioFrame as Frame;

fn frame_new(width: f32, height: f32, wide: bool, layers: bool, tracks: bool) -> Frame {
    Frame::new(width, height, super::super::WIDTH, wide, layers, tracks)
}

impl Workspace {
    pub(super) fn frame(&self, w: &Window) -> Frame {
        let size = crate::host::style::visible_size(w);
        let width = size.width / w.rem_size();
        let compact = self.area(w).is_some();
        let wide = width >= compact::WIDE_REM && !compact;
        let layers = self.advanced
            && self
                .rows
                .get(MENU_ROWS)
                .is_some_and(|r| r.iter().any(|b| matches!(b.action, Action::Pick(_))));
        let tracks = self.pane == Pane::Motion
            && self.motion_tool == MotionTool::Timeline
            && self
                .rows
                .iter()
                .any(|r| matches!(r.first().map(|b| &b.action), Some(Action::Track(_))));
        // The area switcher in compact mode and the keyboard hint both
        // occupy space above the stage. Reserve it before restoring scroll.
        let switcher = if compact { 2.5 } else { 0. };
        let hint = if self.cursor.is_some() { 1.9 } else { 0. };
        let mut frame = frame_new(
            width,
            (size.height / w.rem_size()).min(67.) - hint - switcher,
            wide,
            layers,
            tracks,
        );
        if self.advanced && self.canvas_ready() && wide && self.desktop() {
            if self.tools.tree_hidden
                && frame.tree > 0.
                && !matches!(self.cursor, Some((MENU_ROWS, _)))
            {
                frame.canvas += frame.tree + GUTTER;
                frame.tree = 0.;
            }
            if self.tools.inspector_hidden && self.cursor.is_none_or(|(r, _)| r <= MENU_ROWS) {
                frame.canvas += frame.inspector + GUTTER;
                frame.inspector = 0.;
            }
        }
        frame
    }
}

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
    let size = crate::host::style::visible_size(w);
    let width = f32::from(size.width) / rem;
    let display_only = s.trying || s.pane != Page::Layout;
    let expanded = ws.expanded && !display_only;
    let height = f32::from(size.height) / rem;
    let frame = ws.frame(w);
    let full = frame_new(width, height, false, false, false).canvas;
    let (available, limit) = if expanded {
        (full, height.min(67.) - 13.5)
    } else if s.trying {
        (full, (height - 17.).min(27.))
    } else if matches!(s.pane, Page::Desktop | Page::Options) {
        (full - FIELDS - GUTTER, height.min(67.) - 20.)
    } else if display_only {
        if width >= compact::WIDE_REM {
            (full - LOOKS - GUTTER, height.min(67.) - 18.)
        } else {
            (full, (height - 25.).min(16.))
        }
    } else {
        (frame.canvas, frame.height - 2.5 - frame.timeline)
    };
    let limit = limit.max(8.);
    let actual = !display_only && ws.actual_size && ws.pane == Pane::Preview;
    let reveal = ws.reveal.take();
    let target_scale = viewport.rem_px * viewport.zoom / rem;
    let scale = if actual {
        target_scale
    } else if !s.trying && s.pane == Page::Looks && width < compact::WIDE_REM {
        // This stage sits above the swatches and scrolls vertically. Fitting
        // a long page to its short height makes even the title illegible.
        (available / usable).min(1.)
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

#[cfg(test)]
mod tests {
    use super::frame_new;
    #[test]
    fn responsive_columns_keep_the_stage_usable() {
        for w in [59., 71., 80., 106., 284.] {
            let full = frame_new(w, 45., false, false, false);
            let design = frame_new(w, 45., true, true, false);
            let motion = frame_new(w, 45., true, true, true);
            assert!(design.canvas >= 22. && design.tree >= 10. && design.inspector >= 17.);
            assert!(
                (design.canvas + design.tree + design.inspector + 1.5 - full.canvas).abs() < 0.001
            );
            assert_eq!(design.timeline, 0.);
            assert!(motion.timeline > 0. && motion.timeline < motion.height / 2.);
        }
        let small = frame_new(43., 28., false, true, true);
        assert_eq!((small.tree, small.inspector, small.timeline), (0., 0., 0.));
        assert_eq!(
            frame_new(300., 80., false, false, false).canvas,
            frame_new(110., 60., false, false, false).canvas
        );
    }
}
