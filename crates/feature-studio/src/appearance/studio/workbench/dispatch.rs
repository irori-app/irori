//! Selection and navigation share a single dispatch path.
use super::*;
impl Workspace {
    pub(super) fn set_mode(&mut self, advanced: bool) {
        self.advanced = advanced;
        self.motion_tool = MotionTool::Style;
        self.pane = Pane::Design;
        self.shared = false;
        self.variant = None;
    }

    pub(super) fn pan(&self, x: i8, y: i8) {
        let frame = self.canvas_scroll.bounds().size;
        let mut offset = self.canvas_scroll.offset();
        offset.x -= frame.width * (0.75 * f32::from(x));
        offset.y -= frame.height * (0.75 * f32::from(y));
        self.canvas_scroll.set_offset(offset);
    }
    pub(super) fn select_track(&mut self, id: String, event: Option<Event>) {
        self.reveal.set(!self.actual_size);
        self.selected = id;
        self.event = event;
        self.shared = false;
        self.original = false;
    }

    pub(super) fn begin_action(&mut self, action: &Action) -> Dispatch {
        let changes_project = matches!(
            action,
            Action::ClearExtras
                | Action::Project(_)
                | Action::CompleteScreens
                | Action::Start(_)
                | Action::Restore
                | Action::Change(_)
                | Action::Align(..)
        );
        let reset_area = matches!(
            action,
            Action::Mode(_) | Action::Screen(_) | Action::Start(_) | Action::Restore
        );
        if reset_area
            || matches!(
                action,
                Action::Pane(_) | Action::Shared | Action::Variant(_) | Action::Portable
            )
        {
            self.marked.clear();
        }
        if reset_area || matches!(action, Action::Pane(_)) {
            self.actual_size = false;
            self.canvas_scroll.set_offset(Default::default());
        }
        let pick = matches!(action, Action::Pick(id) | Action::Track(Rule{target:id,..}) if *id != self.selected);
        let switch = match action {
            Action::Pane(_) => Some(Area::Inspector),
            Action::Mode(true) | Action::Start(_) => Some(Area::Canvas),
            Action::Play(Play::Running(..) | Play::Still(_))
            | Action::ActualSize
            | Action::Pan(..) => Some(Area::Canvas),
            _ => None,
        };
        if matches!(action, Action::Pick(_)) {
            self.tools.floating = true;
        }
        if matches!(
            action,
            Action::Pane(_)
                | Action::Mode(_)
                | Action::Screen(_)
                | Action::Start(_)
                | Action::Restore
                | Action::Change(Edit::Remove)
        ) {
            self.tools.hover = None;
            self.tools.floating = false;
        }
        if matches!(action, Action::Start(_) | Action::Restore) {
            self.clear_screen_locks();
        }
        self.demo.clear();
        if reset_area {
            self.styles = false;
            self.options_open = false;
            self.outline = false;
        }
        if pick {
            self.outline = false;
            self.timeline_scroll.set_offset(Default::default());
            self.inspector_scroll.set_offset(Default::default());
        }

        Dispatch {
            changes_project,
            reset_area,
            pick,
            switch,
        }
    }
}
